# block16 implementation plan

Generated from the audited pseudocode draft in src/lib.rs (source of truth:
notes/devlog.md topmost section). Each milestone ends compiling + green tests.
Milestones are ordered so the allocator lands first — everything else derefs
through it.

## M0 — substrate
- consts: `BLOCK = 4096`, `DATA = 4080`, `TAIL = 28`, `WORD = 2`, `CLASSES = 14`,
  `MAX_VALUE = 2046` (class 9 ceiling; see lib.rs region math).
- `BlockHeader` (repr(C), 16 B): `stack_top`, `heap_front`, `cap`, `ptr`.
  `Block` (repr(C, align(4096))): header + data.
- raw region access (safe indexing), `from_disk` fixup (`ptr = base + 16`;
  serialized form writes `ptr = 16`).
- tests: layout canaries — `size_of::<BlockHeader>() == 16`,
  `size_of::<Block>() == 4096`, field offsets, header round-trip through
  save/load.

## M1 — pointer types
- `H<T>`, `Rel<T>`, `S<T>`, `FatS<T>` — u16 fields, crate-private ctor.
- no Clone/Copy on any of them (soundness law 1).
- tests: ctor privacy only (compile-level), nothing else yet.

## M2 — allocator core
- class math: `class(cap_words) = tz(cap_words) - 1`; slot(c) = `4 << c`.
- live/free slot read/write via `read_unaligned`/`write_unaligned`.
- `alloc(len)`: range-check (`len + 2 > usable` → CapErr) → class → pop →
  **split-scan** (first nonempty higher class, halve down, rewriting the kept
  half's prefix each time) → front carve → write prefix+data, **zero the slack**
  → `(H, cap_data)`.
- `free(h)`: prefix → class → zero span → push head. stale h = caller bug
  (documented; TAIL index panics on garbage class).
- tests: alloc/free round-trip; every class boundary (len 0..2046 sweep,
  class asserted per len); zero-record (fill freed slot with pattern, re-alloc,
  slack is zero); exhaustion CapErr; split-scan drains a big slot before
  carving the front; front never crosses stack_top.

## M3 — realloc
- same class → in place; larger → alloc + copy + free (fail-early order);
  smaller → split, kept-half prefix rewrite, multi-class = repeated halving.
- tests: grow/shrink across classes, contents preserved, old chunk freed
  exactly once (list invariants hold after).

## M4 — coalesce
- reached only on: class empty ∧ no splittable higher slot ∧ no front room.
- gather all lists → sort by offset → merge touching same-class pairs upward
  → re-run alloc path → CapErr.
- tests: fragmentation → large alloc recovers (interleave alloc/free to
  manufacture adjacent same-class frees); idempotence (coalesced lists
  re-coalesce to nothing).

## M5 — stack
- `push<T: Sized>` (packed write, front-relative `S<T>`), `pop<T>`.
- `extend`/`shrink` on `FatS<T>`, **topmost-only**, else Err.
- stack failure = heap collision → caller frees/pops (documented contract).
- tests: LIFO order, topmost rule rejects buried extend, pop restores exact
  bytes, push/pop interleaved with heap allocs (collision → CapErr).

## M6 — deref seams (soundness-critical)
- data region behind `UnsafeCell`; `Block: !Sync` (law 3).
- `DerefBlock` for `H`/`S` (deref/deref_mut, `&Block`); `deref_rel` /
  `deref_rel_mut` (base `&H` / `&mut H`) with the **mandatory bounds check**
  against the base chunk's prefix cap (law 4).
- laws 1/2/5 enforced by signature; law 6 recorded for the future derive.
- tests: mutable resolutions collide on the one `&mut H` (compile-fail
  where possible); forged Rel (huge off/len) → bounds panic, no OOB;
  live view blocks allocator ops (compile-level).
- **run miri from here on** (`-Zmiri-disable-isolation`).

## M7 — Archive + primitives + String
- `Archive` (Handle: Eq, RelHandle: Copy + Eq, View, heap_size, archive,
  delete, view, view_mut), `RelOrd` (rel_cmp, rel_cmp_h, rel_cmp_at).
- primitives: Handle = RelHandle = Self, heap_size 0.
- String handles + chunk = raw bytes. **defaults taken, revisit with
  benches**: no compare prefix, no inline cutoff, `""` = real min-class chunk
  (keeps off==0 free for later sentinel use).
- tests: archive/delete round-trip; delete-then-reuse zero-record; rel_cmp
  vs a native `String` model across lengths; heap_size exactness.

## M8 — Vec<T> + nested growth
- `VecHandle`/`VecRel`; chunk = [RelHandle × len][children data]; the
  worked example (Array<Array<u32>> 4×2 = 48 B) as a pinned test.
- growth: top-level = `realloc(base)` (memcpy, chunk-relative offsets
  survive); nested = cascade realloc of the enclosing chunk + child-tail
  rewrite. the devlog's Vec-cap-in-parent-slack alternative stays deferred.
- tests: nested Vec growth via cascade (data intact, one free frees the
  nest), slot access through `&mut base` (law 2).

## M9 — adversarial integration
- property test vs a model (`Vec<(Vec<u8>, …)>`): random
  archive/delete/realloc/extend sequences assert byte-equality with the model
  and allocator invariants (no leaked free slots, front + Σslots + stack ==
  region) after every step.
- full miri run; then benchmarks (deferred to benches crate, separate pass).

## Explicitly out of scope
derive macro; block grow (fixed 4096); coalesce tuning; compare-prefix and
cutoff decisions (M7 defaults, bench-driven revisit); doa BlockSet port.

## Open decisions needing the user (do not silently settle in code)
1. header `cap` semantics + H origin edge (region end vs block end).
2. fixed 4096 vs parameterized block size.
3. string compare prefix / cutoff (M7 ships defaults).
4. debug freed-slot canary — worth it?
