//!block16 — a serializable miniature memory.
//!
//! A database index wants its data in a program-memory shape — pointers,
//! growth, mutation — but it must also survive to disk and back without a
//! parse. block16 is that shape: a fixed 4096-byte allocation that behaves
//! like a tiny memory space. It contains a STACK growing up from the bottom
//! of the region and a HEAP growing down from the top of the same region,
//! and hands out unique pointers where a program would use 8-byte
//! addresses. The region is just bytes, so saving is a blit — zero-copy to
//! disk, zero-copy back, valid wherever it lands. u16 pointers: 4096 fits
//! a u16 offset, so every pointer a stored structure holds costs 2 bytes
//! instead of 8.
//!
//! Three laws fall out of "blitted to disk verbatim":
//! 1. NO SILENT PADDING. two leak vectors, each with its own law:
//!    (a) DELETED DATA. freed bytes survive until overwritten — and a
//!        later value never writes its padding, so deleted bytes can sit
//!        inside a later value's padding and ride straight into the file.
//!        closed by ZERO-ON-DELETE (§4): every release path zeroes, in
//!        every storage mode. packing alone does NOT close this.
//!    (b) PADDING GARBAGE. a rust move may copy a value's padding bytes
//!        (unspecified — assume a full-width memcpy), carrying stale
//!        process memory into the block. closed by making padding
//!        non-silent: every STORED FORM is one of
//!        - PACKED: #[repr(packed)], align 1 — padding cannot exist.
//!          deref returns &Packed<T> (the GAT Item swap, §2).
//!        - ZERO-PADDED: #[repr(C)] with explicit [u8;N] fields inserted
//!          wherever the compiler would pad, zeroed at construction —
//!          native alignment, deref returns &T.
//!        the zero-pad derive is the hard one: pad positions must be
//!        computed for composite handles AFTER reordering (heap fields
//!        first) and the fillers emitted — a lot of complexity, but not
//!        impossible. primitives are trivial either way.
//!    BOTH modes close BOTH vectors; which one wins on performance is
//!    the experiment this crate exists to run, once it's built.
//! 2. ZERO-RECORD. freed bytes linger until overwritten; a saved block
//!    would expose deleted data. so every freed or slack span is zeroed
//!    before it can sit in a block that reaches a file.
//! 3. UNIQUE POINTERS. every allocation returns a pointer owned by its
//!    recipient, and NO pointer type in this crate is Copy or Clone — a
//!    duplicated pointer is an alias, and aliasing through a deref'd
//!    region is how soundness dies. owning the pointer = owning the data.
//!
//! Layering (each layer reviewed before the next is written):
//! - BLOCK (§1-4): bytes, pointers, the allocator, the stack. its pointers
//!   are untyped — `H` names a byte span; typed handles come later.
//! - ARCHIVE (§5, drafted — under review): typed storage — a trait +
//!   handle types that map rust values into block chunks, one chunk per
//!   value.
//! - DERIVE (last): generates archive impls for composite types — the
//!   zero-pad fork of law 1(b) is its central problem.

// ═══════════════════════════════ 1. data structure ══════════════════════
//
// #[repr(C, align(4096))]
// struct Block {
//     header: BlockHeader,   // 16 bytes
//     data:   [u8; 4080],    // the region
// }
//
// BlockHeader (16 bytes, repr(C)):
//   stack_top : u16   // region offset: the stack's first free byte
//   heap_front : u16  // region offset: the heap's lowest occupied byte
//   cap       : u16   // the region's size, 4080 — the anchor every
//                     // back-relative offset resolves against. constant
//                     // while the block size is fixed; stored so a future
//                     // grow doesn't change pointer math.
//   ptr       : usize // in RAM: address of `data` — the header stands
//                     // alone, pointing at the region. serialized as 16,
//                     // the region's relative position right after the
//                     // header; a loader fixes it up from the block's
//                     // real address.
//
// two coordinate systems, one per growth direction:
//   FRONT-RELATIVE: region offset from byte 0. the stack's system.
//   BACK-RELATIVE: distance from the region's back edge (cap), i.e.
//     region_offset = cap - off. the heap's system. H is back-relative so
//     every heap pointer is an offset, never an address — a blitted block
//     is valid wherever it lands.
//
// region layout:
//
//   [0 .. stack_top)          STACK, grows up
//   [stack_top .. heap_front) free gap — nameless, unowned
//   [heap_front .. 4060)      HEAP, grows down
//   [4060 .. 4080)            TAIL — 10 freelist heads, 20 bytes, FIXED
//
// the heap grows DOWN (chunk starts move toward 0 as it allocates): a
// textbook slab carves upward, this one is reversed because H's offsets
// measure from the back edge and the tail must sit at the fixed back end.
//
// ── size classes ──────────────────────────────────────────────────────
// WORD = 2 bytes. class c ⇒ total(c) = 4 << c chunk bytes, prefix
//   included; usable(c) = total(c) - 2. the class names the WHOLE slot,
//   not the usable span, so slots stay power-of-2 and buddy math holds:
//   one class-(c+1) chunk splits into two class-c chunks (an 8-byte chunk
//   splits into two 4-byte chunks — usable drops 6 → 4), and two
//   ADJACENT class-c chunks merge into one class-(c+1) chunk. 10 classes
//   (c: 0..=9) → totals 4 .. 2048, usable 2 .. 2046, the most a
//   4060-byte heap front can ever hold (class 10's 4096 does not fit).
//   the max allocatable value is therefore 2046 bytes — a contract of
//   class-based sizes at this block size.
//
// TAIL: [Option<NonZeroU16>; 10] — TAIL[c] is the head link of class c's
//   freelist. a link is the head chunk's H.off (0 = list end). the tail
//   is fixed size + position FOREVER: growing it would slide the heap and
//   stale every live H.
//
// ENDIANNESS: every multi-byte integer stored in the region or header —
//   prefix, next link, tail link, header fields — is LITTLE-ENDIAN
//   (from_le_bytes / to_le_bytes), never native: saved blocks are
//   portable and byte-deterministic, and on LE hosts (x86-64, aarch64)
//   the bytes are native anyway. all reads are unaligned regardless.
//
// ── chunk shapes ──────────────────────────────────────────────────────
// a chunk is a total(c)-byte interval [lo, lo + total(c)) in the region.
// the FIRST word (lowest offset, toward the stack) is the prefix word:
//
//   live chunk:   [ class: u16 ][ data, usable(c) bytes ]
//     the prefix stores the CLASS INDEX — free reads one u16 and indexes
//     the tail directly. H points at the DATA start, never the prefix:
//       H.off = cap - (lo + 2)
//
//   free chunk:  [ next: u16  ][ zeroed ]
//     the prefix word is reused as `next` — the next free chunk of the
//     SAME class, as its H.off (0 = list end). free chunks carry no size:
//     class membership implies it. per-class lists are LIFO.
//
// invariants:
// - every chunk in TAIL[c]'s list has total(c) bytes and its links name
//   only same-class chunks.
// - a free chunk's data span is zeroed at free time (law 2) and stays
//   zeroed: alloc only writes into it.
// - the free gap is never a chunk: alloc can only pop a list or carve the
//   front; it cannot merge with the gap.
// - the free gap is always ZERO (the gap law, section 4): every release
//   path zeroes what it releases and a fresh block's region starts
//   zeroed — so alloc's front carve and stack extend inherit zero bytes
//   and never zero anything themselves.

// ═══════════════════════════════ 2. interface ══════════════════════════
//
// pub struct H { off: u16 }   // unique pointer to a heap chunk's data.
//                             // NOT Copy/Clone. constructible only by
//                             // Block (private fields).
//
// impl Block {
//     /// reserve `len` usable bytes; returns the pointer plus the usable
//     /// capacity actually granted (>= len, class-rounded) — the max
//     /// len storable without realloc. the chunk comes back ZEROED and
//     /// unwritten: the caller writes through deref_mut — one pass, no
//     /// intermediate buffer.
//     pub fn alloc(&mut self, len: u16) -> Result<(H, u16), CapErr>;
//
//     enum CapErr { Full, Oversized }
//       // Full: class empty and the front would cross the stack.
//       // Oversized: len alone exceeds the max class (2046).
//
//     /// release a chunk. consumed. stale/foreign h is a caller bug:
//     /// the class read from garbage panics via the tail bounds — never
//     /// memory-unsafe, but the block's lists may already be corrupted.
//     pub fn free(&mut self, h: H);
//
//     /// resize a chunk's usable span, in place where the class allows:
//     /// same class → h unchanged, nothing moves. larger class →
//     /// alloc + copy + free, in that order — on Err the old chunk is
//     /// untouched (fail-early). smaller class → in place, capacity stays
//     /// oversized (first draft; splitting is a later refinement).
//     pub fn realloc(&mut self, h: H, new_len: u16) -> Result<(H, u16), CapErr>;
//
//     // DEREF SURFACE — one GAT trait pair instead of per-pointer methods:
//     //   trait DerefIn    { type Item<'a>;
//     //       fn deref<'a>(&self, blk: &'a Block) -> Self::Item<'a>; }
//     //   trait DerefInMut { type Item<'a>;
//     //       fn deref_mut<'a>(&mut self, blk: &'a Block) -> Self::Item<'a>; }
//     // impls:
//     //   H       → Item<'a> = &'a [u8] / &'a mut [u8]   the chunk's full
//     //                                        usable span — slice to own len.
//     //   S<T>    → Item<'a> = &'a T / &'a mut T         sound because
//     //                                        placement is aligned to
//     //                                        align(T) (§4)
//     //   FatS<T> → Item<'a> = &'a [T] / &'a mut [T]     cap elements
//     // Item is a GAT so the borrowed form is SWAPPABLE without touching
//     // call sites: a planned benchmark variant of this crate sets
//     // Item<'a> = &'a Packed<T> / &'a [Packed<T>] — the packed-vs-
//     // unpacked performance experiment. the CONTRACT is fixed regardless:
//     // deref_mut takes &mut of the pointer, &self on Block (interior
//     // mutability, law 2), and the pointer is the lock.
//
//     // the stack surface — S<T>/FatS<T>, push/pop/extend/shrink/get/set
//     // — is section 4 below.
// }
//
// ── soundness laws (a violation is an unsoundness, not a style slip) ────
// 1. no pointer type is Copy or Clone — block's H now, archive's handles
//    later. exclusivity comes from ownership, nowhere else.
// 2. deref_mut takes &mut of the POINTER (the pointer is the lock) and
//    &self on Block — the data region sits behind an UnsafeCell. two
//    mutable derefs of one span collide on the single &mut pointer.
// 3. any live deref/deref_mut borrows &Block, blocking every allocator op
//    (they need &mut Block) for the borrow's lifetime — no re-entrancy.
// 4. Block is !Sync (the UnsafeCell). single-threaded, or externally
//    locked by the consumer. no interior synchronization, ever.

// ═════════════════════════ 3. implementation pseudocode ════════════════
//
// constants:
//   WORD = 2, CLASSES = 10, TAIL_BYTES = 20, REGION = 4080
//   total(c)  = 4 << c                       // prefix included
//   usable(c) = total(c) - 2
//   class_for(len) = smallest c with total(c) >= len + 2
//                 // = ceil_log2(max(len + 2, 4)) - 2
//
// ── alloc(len) → Result<(H, u16), CapErr> ──────────────────────────────
//   // up-front: the ONLY len-based failure, checked before any indexing
//   if len > usable(CLASSES - 1) { return Err(CapErr::Oversized) }
//   c = class_for(len)
//
//   chunk = match TAIL[c] {
//       Some(link) => {
//           // POP the class list — O(1), the common path
//           lo = cap - link - 2                       // link is an H.off
//           next = read_u16_le(region[lo .. lo + 2])  // popped chunk's prefix word
//           TAIL[c] = NonZeroU16::new(next)           // 0 → None: list drained
//           lo
//       }
//       None => {
//           // FRONT CARVE — the reversed slab step
//           t = total(c)
//           if heap_front - t < stack_top { return Err(CapErr::Full) }  // heap meets stack
//           heap_front -= t
//           heap_front
//       }
//   }
//
//   write_u16_le(region[chunk .. chunk + 2], c)       // prefix = class index
//   // NO zeroing pass: the gap law guarantees the span is already zero —
//   // a popped slot was zeroed at free, a front carve inherits the zero
//   // gap. debug_assert spot-checks the invariant.
//   return (H { off: cap - (chunk + 2) }, usable(c))
//                                                     // no copy: the data
//                                                     // write is the
//                                                     // CALLER's, via
//                                                     // deref_mut
//
// ── free(h) ────────────────────────────────────────────────────────────
//   lo = cap - h.off - 2                              // chunk start
//   c = read_u16_le(region[lo .. lo + 2])              // prefix = class
//   assert c < CLASSES                                // stale h dies here
//   zero region[lo + 2 .. lo + total(c)]              // law 2, the freed span
//   write_u16_le(region[lo .. lo + 2], TAIL[c].map_or(0, |l| l.get()))
//                                                     // prefix becomes `next`
//   TAIL[c] = NonZeroU16::new(h.off)                  // push at the head, LIFO
//
// ── realloc(h, new_len) → Result<(H, u16), CapErr> ─────────────────────
//   lo = cap - h.off - 2
//   c = read_u16_le(region[lo .. lo + 2])
//   if new_len <= usable(c) { return Ok((h, usable(c))) }           // in place
//   (h2, _) = alloc(new_len)?                                       // fail-early
//   copy usable(c) bytes from region[lo + 2 ..] → h2's span         // whole old span
//   free(h)                                                         // after the copy
//   return Ok((h2, usable(class_for(new_len))))
//
// ── deref / deref_mut ──────────────────────────────────────────────────
//   lo = cap - h.off - 2
//   c = read_u16_le(region[lo .. lo + 2]); assert c < CLASSES
//   &region[lo + 2 .. lo + total(c)]        // deref_mut: same, through
//                                           // UnsafeCell, h taken &mut
//
// ── known simplifications of this draft (recorded, not hidden) ──────────
// - no SPLIT (yet): a class-c miss carves the front even when a
//   higher-class chunk could halve down to serve it. buddy math is CLEAN
//   under total-based classes: split a class-(c+1) chunk [lo, lo+2t) into
//   two class-c halves [lo, lo+t) and [lo+t, lo+2t), push the sibling
//   half onto class c's list, pop it. a split-scan over classes > c
//   before carving the front is the first refinement.
// - no COALESCE (yet): two ADJACENT same-class frees merge into one
//   class-(c+1) chunk — also clean now. on-demand merge on a Full err
//   is the second refinement.
// - shrink keeps the oversized class: the freed bytes are trapped until
//   the whole chunk is freed (or until split arrives).
// - alloc/free are pub: the archive layer (and its implementors) build on
//   them; consumers of datastructures never see them.

// ═══════════════════════════════ 4. the stack ══════════════════════════
//
// the stack is the front-relative half: raw runtime values — sized T's —
// and arrays of them, LIFO. two storage modes, chosen by the pushed type:
//   UNPACKED: T's natural form. placement bumps stack_top up to align(T)
//     (skipped bytes zeroed), stride size_of::<T>() — so &T / &[T] are
//     sound, aligned, NATIVE accesses. zero-initialized at creation (gap
//     law), zeroed at release.
//   PACKED: Packed<T> (#[repr(packed)], align 1) — no bump, items butt
//     together, access is unaligned. Packed<T> is only sound over PAD-FREE
//     T: a &T through a packed location is UB when align(T) > 1 (hard
//     rustc error on packed-field refs), and wrapping does NOT strip T's
//     internal padding. pad-freedom is compositional — a packed struct
//     over pad-free fields is pad-free, primitives are the base case, the
//     derive guarantees it for handles.
//
// ── stored form ────────────────────────────────────────────────────────
// S<T>     one item at [off, off + size_of::<T>()), off aligned to
//          align(T).
// FatS<T>  an array of cap elements at [off, off + cap·size), aligned to
//          align(T). NO len: deref is the full &[T] of cap elements — the
//          logical length is the caller's business, stored beside the
//          array or in the owning structure.
//
// ── interface ───────────────────────────────────────────────────────────
// pub struct S<T> { off: u16 }               // unique item ptr, NOT Copy
// pub struct FatS<T> { off: u16, cap: u16 }  // unique array ptr, NOT Copy
//
// impl Block {
//     /// store one T (aligned placement; push Packed<T> for the dense
//     /// mode). Err(Full): the stack would cross the heap — the caller
//     /// bites the bullet: free heap or pop first.
//     pub fn push<T: Sized>(&mut self, t: T) -> Result<S<T>, CapErr>;
//
//     /// take one T back. consumes s. s must name the TOP item — the
//     /// s.off + size == stack_top check doubles as a type/size check;
//     /// an equal-size wrong-type pop is an undetectable caller bug.
//     /// not-top PANICS (same class as a stale H). BY VALUE: pop is a
//     /// release — the span is zeroed (gap law), so no &T may outlive
//     /// the call.
//     pub fn pop<T: Sized>(&mut self, s: S<T>) -> T;
//
//     /// allocate a zeroed array of cap elements.
//     pub fn push_array<T: Sized>(&mut self, cap: u16) -> Result<FatS<T>, CapErr>;
//
//     /// grow the TOPMOST array by `by` elements — topmost-only: stack
//     /// data never moves, and only the top borders the gap. new bytes
//     /// are gap-law zero; the caller fills via deref_mut.
//     pub fn extend<T: Sized>(&mut self, s: FatS<T>, by: u16)
//         -> Result<FatS<T>, CapErr>;
//
//     /// drop elements [to..cap): zeroes them, cap = to. any depth —
//     /// the dropped bytes are inside the array's own span. if topmost,
//     /// also retreats stack_top (physical release).
//     pub fn shrink<T: Sized>(&mut self, s: FatS<T>, to: u16) -> FatS<T>;
//
//     /// physically release the TOPMOST array: zeroes, retreats
//     /// stack_top. a buried release would fragment the stack — LIFO
//     /// discipline: pop what's above first. the caller reads items out
//     /// first.
//     pub fn pop_slice<T: Sized>(&mut self, s: FatS<T>);
// }
// // deref: S<T> → &T / &mut T, FatS<T> → &[T] / &mut [T], through the
// // §2 trait pair — aligned placement is what makes the &T sound.
//
// ── pseudocode ──────────────────────────────────────────────────────────
//   size = size_of::<T>(), align = align_of::<T>()  // Packed<T>: align 1
//
//   push(t):
//     base = align_up(stack_top, align)
//     if base + size > heap_front { return Err(CapErr::Full) }
//     zero  region[stack_top .. base]          // alignment gap (gap law)
//     write region[base .. base + size], t
//     s = S { off: base }; stack_top = base + size
//
//   pop(s):
//     assert s.off + size == stack_top       // topmost + type/size check
//     t = read region[s.off .. s.off + size] as T
//     zero region[s.off .. s.off + size]     // gap law
//     stack_top = s.off                      // alignment gap below dies zeroed
//     return t
//
//   push_array(cap):
//     base = align_up(stack_top, align)
//     need = cap · size
//     if base + need > heap_front { return Err(CapErr::Full) }
//     zero region[stack_top .. base]         // alignment gap; items are
//                                             // gap-law zero already
//     stack_top = base + need
//     return FatS { off: base, cap }
//
//   extend(s, by):
//     assert s.off + s.cap·size == stack_top   // topmost-only
//     if stack_top + by·size > heap_front { return Err(CapErr::Full) }
//     stack_top += by·size; s.cap += by         // bytes: gap-law zero
//     return s
//
//   shrink(s, to):
//     assert to <= s.cap
//     topmost = s.off + s.cap·size == stack_top
//     zero region[s.off + to·size .. s.off + s.cap·size]   // gap law
//     s.cap = to
//     if topmost: stack_top = s.off + to·size  // physical release
//     return s
//
//   pop_slice(s):
//     assert s.off + s.cap·size == stack_top
//     zero region[s.off .. s.off + s.cap·size]
//     stack_top = s.off
//
// ── the leak contract: ZERO ON DELETE, REGARDLESS ──────────────────────
// the threat: push(SSN), pop it, save the file, read it back — the SSN
// bytes are still there, even though they were deleted. packing does NOT
// close it: deleted data can survive inside the padding of a bigger
// packed value that was written after. so every release path (pop /
// shrink / pop_slice / free) zeroes what it releases, in BOTH storage
// modes — and creation zeroes the region once at block construction;
// after that the gap law keeps unwritten bytes zero.
// residual, UNPACKED mode only: assigning over a LIVE element may copy
// the source value's padding garbage (a move may memcpy the full width;
// assume it does) — process garbage, not deleted records. pad-free
// types are immune; the packed-mode variant (Item = &Packed<T>, §2)
// eliminates it wholesale. that variant is the packed-vs-unpacked
// benchmark, the experiment this crate exists to run.
// within an ARRAY, byte hygiene of live-but-abandoned slots — e.g. a
// datastructure holding FatS<MaybeUninit<T>> — is the datastructure's
// concern: the block guarantees zero at creation and zero at release,
// and using MaybeUninit is signing up for zeroing your own uninit data.
//
// ── simplifications of this draft ───────────────────────────────────────
// - equal-size type confusion on pop is undetectable (a tag costs bytes
//   on every item).
// - the gap law is enforced at every release site by hand; a debug sweep
//   asserting [stack_top .. heap_front) all-zero pins it. interior dead
//   bytes — alignment gaps, buried shrink tails — are zeroed at their
//   creation/release sites and are invisible to the sweep.

// ═══════════════════════════════ 5. archive layer ═══════════════════════
//
// GOAL: typed storage over the raw block. a rust value becomes ONE
// continuous heap chunk plus a small stored Handle that names it.
// datastructures hold Handles, compare through Views, mutate in place,
// and free once. nothing is materialized unless a caller asks.
//
// the trait splits in TWO. the decision of where data ends up — handle
// or heap — needs CONTEXT (inside a Vec? a composite? top-level?) that
// leaf types don't have. so leaves get a context-free seam, and the
// consumer-facing seam owns placement:
//
//   PRIMITIVE — size, len, save, view. knows bytes, nothing else: no handle,
//     no block, no allocation.
//   ARCHIVE  — placement, alloc, the Handle. composites and containers
//     implement it; the derive generates composites' impls on top of
//     their fields' Primitive impls. (the former one-trait Archive is
//     dead: heap_size on a stack-native type was a lie — Vec<u32> needs
//     4·len, not 0.)
//
// ── data layout ────────────────────────────────────────────────────────
// every archived value owns exactly ONE chunk; its whole nested layout
// lives inside, so free is one free and failure is pre-mutation (size is
// asked FIRST, alloc is fallible, nothing has been written on Err).
// THE METADATA LAW: BYTES ARE NEVER SELF-DESCRIBING. saved data carries
// no counts, no lens, no extents — the owner ONE LEVEL UP describes it,
// in exactly two shapes:
//   HANDLE FIELDS — for named fields: R (offset, ELIDED when the first
//     heap field) + a len where a count is underivable. lives wherever
//     the datastructure puts it.
//   SLOT ENTRIES — for container items: END offsets, front-loaded into
//     the container's chunk, ahead of the item data. item i spans
//     (end_{i-1} .. end_i), item 0 spans (0 .. end_0) — the next item
//     starts exactly where the previous ended. and the container's own
//     data extent IS slot[len-1]: ENDS, not starts, is what lets every
//     container handle stay { R, len } — the extent rides the array,
//     never the handle.
// the elide symmetry survives on the handle side only: THE FIRST HEAP
// FIELD STARTS AT 0, its R is never stored (a ZST () marker, or no
// field).
//
//   pub struct R(u16)   // a field's spot inside its parent chunk.
//                       // chunk-relative; resolves only through the
//                       // parent's base H + &Block, BOUNDS-CHECKED
//                       // against the base chunk's prefix cap (R is
//                       // user-forgeable, the check is the gate).
//                       // NOT Copy. replaces per-type RelHandles —
//                       // they were ugly and bought nothing.
//
//   Handle  the form a datastructure holds: { base: H, then per field:
//           R (elided if first) + len for containers, native bytes for
//           inline fields }, field names MIRRORING the source struct.
//           PACKED or ZERO-PADDED (law 1b). NOT Copy.
//   View    the materialized borrowed form over the field's byte span
//           — lifetime-tied to &Block. Ord is NOT a blanket bound:
//           bounds are the consumer's (a datastructure wants Ord; the
//           derive emits it on views where the fields allow).
//
//   placement rule (the derive's core, from #[key] marks on fields):
//     a field rides the handle in its NATIVE form iff it is marked
//       #[key] with View: Sized — or View: Sized and data size <= 4
//       (2 words: cheaper inline than an R);
//     otherwise it goes on the heap and its handle field is R(u16) —
//       EVEN IF it is a fixed-size type.
//
// what an owner must store per item/field — view takes the byte SPAN,
// so the owner always knows the EXTENT, never just the start:
//   CONST-SIZE data (scalars): NOTHING — extent = count·stride, and
//     the count lives in the owner's own metadata.
//   VARIABLE data: the START (2 bytes), elided for the first.
//   plus a LEN whenever it is not derivable from extent: extent always
//     gives CAP (how many items FIT); len == cap iff EXACT-FIT. a
//     String is exact-fit leaf data — its byte extent IS its len. an
//     Array is exact-fit by contract. a Vec is SEMI-GROWABLE (cap > len
//     allowed, slack zero) — its len must be stored where its owner
//     cannot derive it.
//   handle fields by kind (the derive emits these) — extents NEVER
//   ride the handle:
//     scalar inline (#[key] or <= 4 bytes) → native, no R
//     String  → R only — extent = the NEXT heap field's R − its own
//               (fields are laid tight; a String's len IS the next
//               field's R). the one exception: a TRAILING String has
//               no neighbor — the handle then carries the composite's
//               data end, one word, emitted only for that case.
//     Vec / Array → R + len — extent = the container's own
//               slot[len-1] (or len·stride for const-size items)
//   slot entries — ENDS (not starts), size decided by the item type
//   at compile time:
//       exact-fit items (String, Array) → [e0, e1, …, e_{len-1}]
//       semi-grow items (Vec)           → UNIFORM (end, len) pairs:
//         [(e0,l0), (e1,l1), …]        // len gives the item's own
//                                       // data extent (slot[len-1] /
//                                       // len·stride), the end-gap
//                                       // to the next entry its cap
//       const-size items                → no slot array at all
//   byte ledger vs a starts scheme: ends costs +1 slot word and saves
//   a handle word per container — the same total, but SMALLER handles,
//   and handles are the density that matters (they live in node
//   arrays).
//
// ── interface ───────────────────────────────────────────────────────────
// trait Primitive {                    // the leaf seam — no context
//     type View<'a>;                   // &'a str, &'a u32 — packed mode:
//                                      // &'a Packed<T>. NO bounds:
//                                      // consumers bound.
//     type ViewMut<'a>;
//     /// data bytes its save() will write — PURE DATA, no metadata, no
//     /// counts (the metadata law). scalars: a compile-time constant;
//     /// String: its byte len; containers: slot array + item data.
//     fn size(&self) -> u16;
//     /// the count its owner stores: item count for containers, byte
//     /// len for String (exact-fit containers of const-size T derive
//     /// it: size()/stride). scalars: 1, never asked.
//     fn len(&self) -> u16;
//     /// write the saved form into dst — the slot array (an owner
//     /// describing its items) ahead of the items' pure data. dst is
//     /// sized to size(): the slice IS the extent check.
//     fn save(&self, dst: &mut [u8]);
//     /// build a View over the byte span — the slice carries its own
//     /// length; the owner sliced it (start .. extent), so no count
//     /// rides the seam.
//     fn view<'a>(bytes: &'a [u8]) -> Self::View<'a>;
//     fn view_mut<'a>(bytes: &'a mut [u8]) -> Self::ViewMut<'a>;
// }
//
// trait Archive: Sized {                // the consumer seam — placement
//     type Handle: Eq;                  // NOT Copy — but native-valued
//                                        // inline fields are Copy by
//                                        // nature, harmless: values, not
//                                        // pointers.
//     /// size the chunk, alloc ONE zeroed chunk (fail-early), save the
//     /// heap fields into it in one pass, build the handle. on Err
//     /// nothing was mutated.
//     fn archive(&self, blk: &mut Block) -> Result<Self::Handle, CapErr>;
//     /// one free of the chunk. consumed. PANICS on garbage (stale
//     /// base dies in block::free).
//     fn delete(h: Self::Handle, blk: &mut Block);
//     fn view<'a>(h: &'a Self::Handle, blk: &'a Block) -> Self::View<'a>;
//     fn view_mut<'a>(h: &'a mut Self::Handle, blk: &'a Block)
//         -> Self::ViewMut<'a>;          // by VALUE: composite views
//                                         // are borrow-wrappers, not
//                                         // refs
//     // a generic impl covers every chunked Primitive — Handle =
//     // { base, len }, the extent from the container's own metadata
//     // (slot[len-1], or len·stride):
//     //   archive(p) = alloc(p.size())?; p.save(span); { base, p.len() }
//     //   view(h, blk) = P::view(sized span of blk.deref(&h.base))
// }
//
// ── pseudocode: the impls ───────────────────────────────────────────────
//
// SCALARS (u8..u128, i*, char, bool, usize) — Primitive only:
//   size = const; len = 1; save = write_unaligned; view = the
//   unaligned read (mode picks &T vs &Packed<T>).
//   no Archive impl — see the bare-scalar rule above.
//
// STRING — Primitive, exact-fit leaf:
//   size = byte len; len = byte len — its extent IS its count: one END
//     entry describes it inside any container, and inside a composite
//     its extent IS the next field's R
//   save: the raw utf-8, NOTHING else — no len word (metadata law)
//   view(bytes) = &str over bytes                    // the slice IS it
//   top-level: StrHandle { base, len } — 4 bytes (no slot array of
//     its own, so the handle's len is the extent).
//   an INLINE-STR primitive (small strings ride the handle, no chunk)
//   is a LATER option — not now.
//
// ARRAY<T> / VEC<T> — Primitive over items, chunked top-level. THE HARD
// IMPL of this layer (the derive absorbs the difficulty later). the two
// are byte-identical; the type difference is the SLACK CONTRACT:
//   ARRAY = EXACT-FIT: extent == Σ item sizes, always. its len is
//     derivable from extent, so an Array NEVER costs slot bytes for
//     lens — ends alone. no growth: grow = re-archive.
//   VEC = SEMI-GROWABLE: cap >= len allowed, slack zero (law 2).
//     nested Vecs cost (end, len) pairs — the end-gap gives cap, len
//     gives the item's data. growth within cap is FREE (see growth).
//   the container's OWN len lives in its owner's metadata (handle
//     field or parent slot pair) — never in its own chunk.
//   save(self, dst):
//     const-size items → no slot array; cursor = 0
//     exact-fit items  → ends[len] written as saves proceed
//                        (end_i = cursor after item i)
//     semi-grow items  → uniform (end_i, len_i) pairs
//     then per item: item.save(dst[cursor..]); cursor += item.size()
//   view(bytes): item spans = (end_{i-1} .. end_i), item 0
//     (0 .. end_0); the container's data ends at slot[len-1]. semi-grow
//     items: item i's DATA is [start_i .. start_i + its own extent]
//     (from its pair's len), its CAP is the end-gap to the next entry.
//   item(i) is O(1) in EVERY shape — the slot array IS the random
//     access; nothing ever walks.
//   delete (via generic Archive) = blk.free(base) — whole nest, ONE free
//
// COMPOSITE (derive target — the macro comes later):
//   #[derive(Archive)]
//   struct MyArrayOfStrings { array: Array<String> }
//   Handle {                                    // 6 BYTES total
//     heap:  Heap { base: H, array: u16, end: u16 },
//            // array is FIRST → its R elided: the slot is its len
//            // alone (FirstHandleField); end: u16 ALWAYS — the
//            // composite's data extent
//     stack: Stack { array: () },               // dead side
//   }
//   chunk = [e0, e1, e2][str_0][str_1][str_2]   // len 3, strings
//                                               // exact-fit → ends
//                                               // only; the array's
//                                               // extent IS e2
//   with Char8 (a Sized 8-byte type) instead: chunk = [24 flat u8s],
//   same handle — no slot array, extents stride-derived.
//   archive(&self, blk):
//     (sum, at) = Σ Primitive::size(heap fields), prefix-summed
//     base = blk.alloc(sum)?
//     bytes = blk.deref_mut(&mut base)
//     for each heap field i: field.save(bytes[at[i]..])
//                              handle.i = R(at[i])          // elided if 0
//     for each inline field:  handle.i = the native value
//     return handle
//   delete = blk.free(base)
//   view = borrow-wrapper over (handle, blk): a String field's extent =
//     the NEXT heap field's R − its own (its len IS that R); a
//     container field's extent = its own slot[len-1] / len·stride. the
//     handle CLOSES with `end: u16` — the composite's data extent,
//     ALWAYS: the macro cannot know which field is the last HEAP one
//     (a type-nature fact), and a trailing String has no other bound.
//     +2 bytes per composite, buys a well-defined chunk extent for
//     accessors, growth cascades, integrity. inline fields return the
//     native value. Ord is field-wise, short-circuit, DECLARATION
//     order.
//
// worked examples:
//   Vec<Vec<u32>>, outer 4, inner 2: outer chunk =
//     [(e0,l0) (e1,l1) (e2,l2) (e3,l3)] then four flat 8-byte inners
//     = 16 + 32 = 48 bytes; handle { base, len: 4 }. inner lens live in
//     the pairs; ONE free for the nest.
//   Vec<String>, len 3: chunk = [e0, e1, e2][utf-8 × 3]; handle
//     { base, len: 3 } — and its extent is e2.
//
// ── growth ──────────────────────────────────────────────────────────────
// views are MUTABLE (immutability is the index layer's policy, not
// ours). the append position is always derivable — in-place growth is
// free until the cap:
//   top-level Vec: append at slot[len-1] (or len·stride — const-size);
//     cap = the chunk's class-rounded usable. grow = save the item
//     into the zero slack, write its end, len += 1. NO realloc.
//   nested item i: cap bytes = the end-gap to the next entry (the
//     last: parent's extent). grow item i within its cap in place,
//     bump the pair's len — neighbors untouched.
//   beyond cap: realloc the ENCLOSING chunk (a cascade, one level per
//     enclosing chunk up to the owning base) — the slot array and
//     every end after the grown item shift, so the parent's pairs and
//     the ancestor handles' Rs are rewritten along the way.
//   Arrays do not grow: exact-fit is their contract.
//
// ── open questions for this layer's review ─────────────────────────────
// 1. string compare prefix (none / 2-char / 8B BE) — every compare
//    reads the chunk; benches decide.
// 2. later primitives, parked: InlineStr (small strings ride the
//    handle), static Array<T, N> (count in the type, handle elides
//    len), a Vec-of-COMPOSITES container (slot entries carrying
//    embedded Fields — see §6's boundary note).

// ═══════════════════ 6. worked composite impls ══════════════════════════
//
// the derive's target output, written by hand once so the macro has a
// spec. two shapes: a MIXED composite, and the composite-in-container
// boundary.
//
// ── example 1: MIXED — inline + String + container fields ──────────────
//
// struct Product {
//     #[key] id: u64,        // inline: #[key] + Sized
//     name: String,          // heap: R (FIRST → elided), NO len —
//                            // its extent IS tags' R
//     price: u32,            // inline: Sized, <= 4 bytes
//     tags: Vec<String>,     // heap: R + len — extent = tags' own
//                            // slot[tags_len - 1]
// }
// chunk = [name utf-8][tags ends][tags strings…]        ONE chunk
//
// struct ProductHandle {               // 20 bytes, packed or zero-padded
//     heap: Heap {                      // the heap-side slots
//         base: H,
//         name: (),                     // R(0) elided — its extent IS
//                                      // tags' R (the neighbor rule)
//         price: (),                    // u32 is inline — dead side
//         tags: (R, u16),               // (r, len) — ends scheme
//         end: u16,                     // the composite's data extent —
//                                      // ALWAYS present: the last HEAP
//                                      // field is a type-nature fact
//                                      // the macro cannot see
//     },
//     stack: Stack {                    // the inline-side slots
//         id: u64,                      // #[key] → inline
//         name: (),                     // String is heap — dead side
//         price: u32,                   // <= 4 bytes → inline
//         tags: (),                     // container is heap — dead side
//     },
// }
// (for a trailing CONTAINER, end is redundant with its own slot[len-1]
// — kept anyway: uniform emission, and growth cascades want it)
//
// impl Archive for Product {
//     type Handle = ProductHandle;
//
//     fn archive(&self, blk: &mut Block) -> Result<ProductHandle, CapErr> {
//         // pass 1 — SIZE. fail-early: nothing mutated on Err
//         let name_len = self.name.len() as u16;       // Primitive::size
//         let tags_len = self.tags.len() as u16;
//         let tags_size = self.tags.size();            // ends + items
//         // pass 2 — ALLOC + LAY
//         let (mut base, _) = blk.alloc(name_len + tags_size)?;
//         let bytes = blk.deref_mut(&mut base);        // &mut [u8], zeroed
//         self.name.save(&mut bytes[..name_len]);      // slice = extent check
//         self.tags.save(&mut bytes[name_len ..]);
//         Ok(ProductHandle {
//             heap: Heap { base, name: (), price: (),
//                          tags: (R(name_len), tags_len),
//                          end: name_len + tags_size },
//             stack: Stack { id: self.id, name: (),
//                            price: self.price, tags: () },
//         })
//     }
//
//     fn delete(h: ProductHandle, blk: &mut Block) { blk.free(h.base); }
//
//     fn view<'a>(h: &'a ProductHandle, blk: &'a Block) -> ProductView<'a> {
//         ProductView { h, blk }
//     }
//     // view_mut: same wrapper over &mut Handle — the handle is the lock
// }
//
// the ACCESSORS — the derive's main codegen. a String field's extent is
// the NEXT heap field's R; a container's is its own slot[len-1]; inline
// fields are plain reads.
//
// impl ProductHandle {
//     fn id(&self) -> u64 { self.stack.id }
//     fn price(&self) -> u32 { self.stack.price }
//
//     fn name<'a>(&self, blk: &'a Block) -> &'a str {
//         let bytes = blk.deref(&self.heap.base);      // bounds-checked
//         String::view(&bytes[..self.heap.tags.0.0 as usize])
//                                          // extent = tags' R — neighbor
//     }
//     fn tags<'a>(&self, blk: &'a Block) -> VecView<'a> {
//         let bytes = blk.deref(&self.heap.base);
//         let (r, len) = self.heap.tags;
//         let s = r.0 as usize;
//         let end = read_u16_le(&bytes[s + 2*(len - 1) as usize..]);
//                                          // tags' own slot[len-1] —
//                                          // the ends array's last word
//         Vec::<String>::view(&bytes[s .. s + end as usize])
//     }
//     fn name_mut<'a>(&mut self, blk: &'a Block) -> &'a mut str { … }
//     fn tags_mut<'a>(&mut self, blk: &'a Block) -> … { … }
//     // mut: blk stays &Block (interior mutability), the HANDLE is
//     // taken &mut — law 2. R is bounds-checked against the base
//     // chunk's prefix cap at every resolution — law 4.
// }
//
// the VIEW — Ord by declaration order, emitted where the fields allow
// (consumer-bound, not trait-bound):
//
// struct ProductView<'a> { h: &'a ProductHandle, blk: &'a Block }
// impl Ord for ProductView<'_> {
//     fn cmp(&self, o: &Self) -> Ordering {
//         self.h.id().cmp(&o.h.id())
//             .then_with(|| self.h.name(self.blk)
//                            .cmp(o.h.name(o.blk)))
//             .then_with(|| self.h.price().cmp(&o.h.price()))
//             .then_with(|| self.h.tags(self.blk)
//                            .cmp(&o.h.tags(o.blk)))
//     }
// }
//
// ── the rule: composites are FLAT — one level only ──────────────────────
//
// a composite's fields must be PRIMITIVES (scalars, String, Array, Vec).
// a nested composite is a COMPILE ERROR in the derive: no
// handle-embedding, no R rebasing, no field seam. cross-composite
// structure is the consumer's business — store a foreign index (another
// block, another chunk) beside the handle and follow it yourself. this
// is the derive's single biggest simplification: every layout rule is
// one-level.
//
// ── example 2: the BOUNDARY — composites are not Primitives ─────────────
//
// a composite has handle-resident metadata (the metadata law), so it
// cannot save as pure bytes — Vec<Product> is NOT expressible as-is.
// arrays of composites live one level UP: the datastructure holds
// FatS<ProductHandle> on the block's STACK (§4) — which is exactly the
// btree-node slot-array shape this crate exists for. a Vec-of-composites
// container (slot entries carrying embedded Fields) is a parked later
// primitive (OPEN 2).

// ═══════════════ 7. derive feasibility — what a macro can know ═════════
//
// the layout rules introspect the fields aggressively — which traits
// they impl, their associated consts — to shape the generated struct.
// can a derive macro do that?
//
// DIRECTLY: NO. a proc macro runs BEFORE type checking — it sees tokens
// only: names, declaration order, attributes, types as strings. it
// cannot ask "does F impl Primitive", cannot read a const, cannot
// resolve <F as Primitive>::View. any design that needs the macro to
// EVALUATE a type's traits is dead on arrival.
//
// INDIRECTLY: YES, wholesale — INVERT the decision. the macro decides
// only what tokens carry; every type-nature question becomes an
// associated type or const on Primitive that the field's own IMPL
// answers, and the compiler substitutes and monomorphizes the answer.
// the macro is a token rewriter; the compiler is the introspector.
//
// ── the trait contract (what every Primitive impl answers) ────────────
//   const IsSized: bool         // the SAVED SIZE is a compile-time
//                               // constant. u32: true; String: false;
//                               // Vec<T>: false.
//   const DerivableSize: bool   // is size() derivable from len()?
//                               // Vec<T> sets it to T::IsSized.
//   const SIZE: u16             // valid iff IsSized — sizes must be
//                               // nameable WITHOUT a value.
//   fn derive_size(len: u16) -> u16 {
//       if Self::IsSized { Self::SIZE * len }
//       else { panic!("size not derivable from len") }
//   }
//   type Handle   // the heap-side slot: R (String) / (R, len)
//                 // (containers) / () for inline types
//   type Stack    // the inline-side slot: the native type for inline
//                 // types / () for heap types
//   type FirstHandleField // the first-heap-position variant, its R
//                         // elided: () for String, the len alone for
//                         // containers, () for inline types
//   type SlotEntry        // () / u16 ends / (u16, u16) pairs —
//                         // consumed by the GENERIC Array/Vec impls,
//                         // no derive involvement at all
//
//   POSITIONAL RULES — first and last HEAP field are type-nature facts
//   the macro cannot see (which slots are () is impl-side). two
//   resolutions, both never-wrong:
//   - FIRST: the macro emits <T0 as Primitive>::FirstHandleField for
//     FIELD 0's heap slot, UNCONDITIONALLY. stack-side types answer ()
//     (their whole heap side is ()), so this is correct for ANY field
//     0: it realizes the elision when heap fields are declared first
//     and degrades to +2 stored bytes when they are not. never wrong.
//   - LAST: `end: u16` ALWAYS — LastHandleEnd is dead. a type-level
//     "last non-ZST" fold (marker-type bools over the field list) is
//     expressible but is exactly the fragile machinery this inversion
//     exists to avoid; +2 bytes per composite buys a well-defined
//     chunk extent (accessors, growth cascades, integrity) instead.
//
// ── the generated handle: TWO members, no sorting ─────────────────────
// sorting fields heap-first would be a macro-time TYPE decision —
// impossible. instead every field appears in BOTH members in
// DECLARATION ORDER, () on its dead side, and the PLACEMENT RULE lives
// in the impls (each impl picks which side is ()). heap gains base
// and end:
//
// struct ProductHandle {
//     heap: Heap {
//         base: H,
//         name:  <String as Primitive>::FirstHandleField,  // ()
//         price: <u32 as Primitive>::Handle,                // ()
//         tags:  <Vec<String> as Primitive>::Handle,       // (R, len)
//         end:   u16,                                       // always
//     },
//     stack: Stack {
//         id:    <u64 as Primitive>::Stack,                 // native
//         name:  <String as Primitive>::Stack,             // ()
//         price: <u32 as Primitive>::Stack,                // native
//         tags:  <Vec<String> as Primitive>::Stack,        // ()
//     },
// }
// the ZSTs cost nothing (packed, law 1b); the macro never reorders,
// never decides, never introspects — one path per field per side.
// (§6's hand-written examples use this exact shape: they are the
// derive's spec, not merely an illustration.)
//
// ACCESSORS are emitted generically and branch on the consts — the
// arms collapse at monomorphization, dead arms vanish:
//   fn name(&self, blk: &Block) -> … {
//       let ext = if <String as Primitive>::IsSized { <String>::SIZE }
//                 else { /* next heap slot / end — the neighbor rule */ };
//       …
//   }
//
// ── consequences, all benign ────────────────────────────────────────────
// - const-branch guards are RUNTIME, not compile-time: misuse
//   (derive_size on Vec<String> outside an IsSized guard) panics at
//   run. the compile-checked alternative is split/sealed traits — impl
//   complexity not worth it now; derive_size stays crate-internal.
// - SIZE is an associated CONST, not the instance size(): a static
//   size must be nameable without a value.
// - #[key] (force-inline a big scalar) is the one override impls
//   cannot bake: the macro emits a WRAPPER path for marked fields —
//   Keyed<T> with its own impl, where-clause on an inline marker
//   trait — and the compile error lands on un-inlinable #[key] fields.
// - "field is not Primitive" fails at the emitted where-clauses —
//   on_unimplemented annotations make it readable.
// - the Ord-on-View impl is its own derive MODE (#[derive(Archive)]
//   vs #[derive(Archive, Ord)]-shaped) so types with unordered views
//   don't fail compilation for consumers who never compare.
// - user-defined Primitives answer the contract above; that contract
//   IS the trait.
// - what stays macro-impossible: field EXISTENCE, COUNT, or ORDER
//   conditioned on a type's traits. the two-member handle means the
//   macro never needs any of them.
