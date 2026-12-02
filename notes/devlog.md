# Structure
The most recent top level entries are towards the top.
This file used to be notes/doa.md

# Structure
The most recent top level entries are towards the top.

moved verbatim from crates/doa/notes/devlog.md 2026-10-27, block-substrate sections only.

# Archive - Recursive vs Clustered
recursive archive for composite types bounds on all the fields also being archive
each gets its own allocation from the block.
if any fail we need to roll back all of them.
each results in a full H ptr in the handle and 2 bytes on the heap per alloc.

inlining makes it 1 allocation per handle. That means the outermost function necessarily behaves differently from the fields. 
Perhaps a branch in archive, perhaps a different trait. 
heap_size is unreliable here, we'd need size and handle::size. 
reason : Vec<u32> - vec needs to go thru each item and ask it its size, if we set heap_size to 0 on stack native types itd be wrong. 
So how do i decide what goes in the handle and what goes on the heap? 
Manual tagging? How...

We dont recur. 
Vec<T> returns <T as Archive>::size() * self.len() , it doesnt ask each item. 
Nah, 2 impls. one where T is sized and one where T is ?Sized, which i believe is the case for &str. 
In the ?Sized case we ask each item its size, in the Sized case we multiply. 

Perhaps archive doesnt take a &Block, and just takes a &mut[u8].
we have Block::archive(&mut self, &T : Archive) -> T::Handle
thats the outermost function that uses alloc, does size checking, gets a &mut[u8] to store T's heap data in, and gives that to T.archive(slot : &mut[u8]) 

so we can recur.

Archive supports size() and archive(). size() is also recursive of course. 
now, how do we build the handle? Its easier if we pretend everything goes on the heap. 
cant do that though...

at the top level, we need to call size() on each field we want to put on the heap, and add them up, then call archive on each in succession on a slice of the allocation.

so that cant be done in a one-size-fits-all block::archive fn.

question - what if one composite type stores a vec of another? 

idk for now but thats a case for composite types not being archive, and instead being something else. 

fundamentally archive needs to not just dump everything into a space on the heap, but put data in either the heap or the handle depending on both context and the item type. 

Maybe we require it to be specified by an attribute macro.
Concretely, the 'key' associated type and key(&self)->&Key fn is the handle. 
The fields that comprise the key are marked by an attribute macro if the derive fn is used, and live on the stack. 

The key fields have to be archive, and their View type has to be Sized. 
The key type is what we call handle. the field names match, so key.a == base.a ; 
Ugh no cuz we can sort by string keys but those have to live on the heap. 

But bounding on View::Sized is good. 
So IF field::view is marked with key and if its Sized, the handle gets it. 
The handle gets a u16 if its ?sized. 

so it goes in the handle as its native type if its marked key and Sized, or its Sized and size <= sizeof(u16)*2
otherwise it goes in the handle as a u16 ptr to a point on the heap, even if its a fixed size type.

impl trait Composite {
    type Handle = CompositeHandle;
    type Offsets : const usize = //number of fields that are stored on the heap - 1;
    fn size(&self) -> (sum,[u16;Offsets]) {
        let mut sum = 0;
        let mut i = 0;
        let offsets = [0;Offsets];
        for $field in self {
            if field as archive::View is Sized && etc.
                continue
            let size = field.size()
            else sum += size;
            offsets[i] = size;
            i+=1;
        }
        return sum
    }
    fn archive(&self,&mut block) -> Handle {
        let (size,layout) = self.size();
        let h : H = block.alloc(size);
        let bytes = block.deref(&mut h);
        $(for $field in composite) {
            let __$field;
        }
        let mut i = 0;
        for field in Self {
            if self.field as archive::View is Sized && key etc..
                __$field = self.field;
            else 
                self.$field.archive(bytes[offset[i] as usize..]);
                __$field = offset[i]
        }
        let handle = Self::Handle { base : h, $field1, $field2, $field3...}
        return handle;
    }
}

so its a compile error if a field of the composite struct isnt archive, and composite itself isnt archive even though it functions similarly. 

furthermore, perhaps... perhaps just dumping a plain primitive into the block as a datatype shouldnt be possible. 

Something needs to make the decision of where the archive's data ends up - in a handle, or in the heap. 
Archive itself doesnt have the context for that. 
It could be inside a Vec<T>, or in a Composite, or not. 

In that case, perhaps i should rename Archive to Primitive, then make Archive the consumer facing trait instead of composite. 

Archive then doesnt define a handle type.
Also the relHandle thing is ugly, just have a newtype R(u16);

New Archive's job is to decide what goes in the handle and what goes in the heap, allocate using the block, build the handle, etc. 

Primitives job is just to report the size of the type's data, save it into a &mut[u8] given to it, and load itself from a (potentially unaligned) &[u8] to a view.


# Back to it
been a bit
i want to inform the next steps based on some simple benchmarks. 
to benchmark we have to build
i think the flow can be as follows 

start with rust std type, say a string s.
archive s with block as a specified type
    check if theres space
    find a spot
    copy the data to that spot
    return a heap handle, containing a unique relative heap pointer to the heap allocation
do something with the heap handle.
it can be inserted on the stack to get a unique stack handle.
stack handles can be used to pop off or extend a stack allocation. 

pointers are thin - the allocation size is stored as a prefix to the heap allocation in the block, and for stack the type must be sized, the pointer is generic over the thing it points to. 

to simplify the *check if theres space first, get position hint, then insert* path from before to something simpler, lets just have alloc be alloc(len) -> Result<(H,cap)> . H is our heap unique pointer which stores the offset to the allocation start relative to the end of the block.

the archive type's archive fn then utilizes that H to construct a handle and returns that. 

an obvious problem is - what if the heap has space, but the stack doesnt after the heap grows? 
I think the consumer has to bite the bullet and immediately free the heap allocation in that case. 

so then the interface 

## Core Interface 
fn alloc(len) -> Result<(H,cap),AllocError>
fn free(H) -> ()
fn realloc(H) -> Result<(H,cap),AllocError>
fn push<T: Sized>(T) -> Result<S<T>, PushError> 
fn pop<T>(S<T>) -> Result<T, PopError>
fn extend<T : Sized, N1 : const usize, N2 : const usize>(S<[T;N1]>) -> Result<S<T;N2>, ExtendError>
fn shrink<T : Sized, N1 : const usize, N2 : const usize>(S<[T;N2]>) -> Result<S<T;N1>, ShrinkError>

//would be nice to define a trait for H and S to impl to collapse these 4 fns into 2
fn deref_h(&self, &H) -> &[u8]
fn deref_s(&self, &S<T>) -> &T
fn deref_mut_h(&self, &mut H) -> &mut [u8]
fn deref_mut_s(&self, &mut S<T>) -> &T

i was going through and adding self to the various block methods and i realized, each unique ptr should
probably come in a cell or something no? So they can be deref'ed and mutated individually without having to have a &mut block. 

i dont want to synchronize the allocator so pushing/popping/alloc/free still get &mut self, but not item reads/mutates. 

## Archive over top of that

a handle for a type that has 4 strings needs 1 H and 4 relative pointers to positions within the allocation, to the start of each string. Potentially capacities too. 

struct StrHandle {
    h : H,
    len : u16
}

struct RelStrHandle {
    r : u16,
}

struct StrHandle4 {
    base : StrHandle,
    field1 : ()
    field2 : RelStrHandle
    field3 : RelStrHandle
    field4 : RelStrHandle
}

trait Archive {
    type Handle;
    type RelHandle;
    type View;
    const bool Heap;
    fn heap_size(&self)->usize;
    fn archive(&self, &mut block) -> Result<Handle>;
    fn delete(Handle, &mut block) -> Result<()>;
    fn view(&[u8])-> & View;
    fn view_mut(&mut [u8])-> &mut View;
}

the relative offset thing is an optimization implemented by archive to reduce the amount of allocs/frees when inserting something into the block. Its not intrinsic to the block, R is not a block native thing necessarily, theres no deref_relative. 

we could have 
trait Handle {
    type Parent;
    fn base(&self) -> Option<(H,len)>
}

then in the derive for strhandle4

impl Handle for StrHandle4{
    type Parent = Str4;
    fn base(&self) -> Option<(H,len)> { Some(self.base.h, self.base.len) }
}

## Derive Macro Stuff

impl StrHandle4{
    fn field1(&self, &block)->{ block.deref_heap(self.base())[0..self.base().len][0..self.field2] }
    fn field2(&self, &block)->{ block.deref_heap(self.base())[0..self.base().len][self.field2..self.field3]}
    fn field3(&self, &block)->{ block.deref_heap(self.base())[0..self.base().len][self.field3..self.field4] }
    fn field4(&self, &block)->{ block.deref_heap(self.base())[0..self.base().len][self.field4..] }
}

it gets more complex when a composite type contains both sized and unsized data.
we need to be able to list the fields of the struct and tell if FieldN as Archive :: Heap == True. 

struct Mixed {
    price : i32,
    name : String,
    quantity : u32,
    upn : String
}

//sort heap fields, map archive types to corresponding handles
//each field must be archive
//this may have to be done by a build script. 
struct MixedHandle {
    name : StrHandle,
    upn : RelStrHandle
    price : i32,
    quantity : u32
}

we could maybe improve that by sorting the fields where Heap==True to the front/top of the definition. 
Any non-heap field just returns &self.field.

impl StrHandle4{
    fn field1(&self, &block)-> <$field1::Parent as Archive>::View{ 
        if <$field1::Parent as Archive>::Heap {
            if <$field2::Parent as Archive>::Heap {
                <$field1::Parent as Archive>::view(
                    //0..self.field1 because field 1 is implicitly the base since we're packed. 
                    block.deref_heap(self.base())[0..self.base().len][0..self.field2] 
                )
            }
            else {
                <$field1::Parent as Archive>::view(
                    block.deref_heap(self.base())[0..self.base().len]
                )
            }
        }
        else {
            MixedHandle.$field1;
        }
    }
    //then equivalent for field1_mut, field2, etc. 
}

with that , handle.fieldname(&block)->&View, which can be used for comparisons/sorting/whatever other stuff view supports with normal rust traits, no need for duplication since the lifetime of view is tied to the lifetime of the block.

Do i need unsafe cell or something like that for block.deref_x? 
# Next Steps

wondering if all this effort to zero the padding is worth it over just packing the structs and doing 
unaligned reads. if its packed then we dont have to care about where stuff gets dumped in the stack and heap right? 

Gonna make a new crate from scratch, call it block2.

we'll have a 
#[repr(Packed)] struct<T> Packed(T);
that contains our stored data. 

trait Archive2 {
    type Handle;
    fn archive(&self, alloc
}

hold up, instead of the rollback + scattered allocs from before, I want a handle's heap allocation to 
be one continuous packed chunk. That way freeing a handle is simple and our chunks run large. 
so we need to be able to ask the type first, 'whats the size of heap allocation that you need', then ask the allocator 'where can i find a space of that size', then finally 'heres a thing of that size, insert it'. the path has to be fallible so that we can fail early before mutating the heap. 

so archive needs

trait Archive2 {
    type Handle;
    fn heap_size(&self);
    fn archive(&self, &mut allocator) -> Result<Handle>
    fn delete(Handle, &mut allocator) //panic on failure
}

trait PackedAllocator {
    fn try_find_space(&self, size) -> Result<Hint<'_>,CapErr>
    fn alloc(hint, &u8) -> H<T>  
    fn try_alloc(&mut self, &u8) -> Result<H<T>, CapErr>
}

getting rid of the 'heap' const makes a potential interesting optimization - if theres fixed sized fields that we dont care about for ordering the handles, we can shift them off onto the heap to improve the density of a search structure. not going to pursue that yet but its an idea i wanted to write down.

[align(4096)]
struct Block {
    header : BlockHeader, //size 16
    data : [u8;4080]
}

lets think about the layout of a handle then. 

say we have a simple string :

StrHandle {
    ptr : H<T>
    len : u16
}

or going by the stuff below its just a FatH<u8>

then what about 

#[derive(Archive)]
struct TwoStrings {
    a : String,
    b : String
}

struct TwoStringsHandle {
    base : FatH<T>,
    a : off,
    b : off, 
}

raised concern : inlining. The heap-free-tree requires 6 bytes for a free slot so thats the minimum allocation size. Is that per field or per handle now? could maybe get away with 2 for a forward linked list. 

well lets think about code that say, compares the stored strings. 
first it compares a so it wants A to be a handle
if its a union it at least needs its length, otherwise a discriminating bit. 

so i think it needs handles all the way down, individually comparable. 
not like we save any space with base-relative offsets anyway. 

so release what, takes a pointer to the start of the handle's allocation and its size, checks if its adjacent to a free slot (somehow?) then puts it in the free tree.

ok well, comparison between 2 T by default is element-wise. 
naively its 
self.a.cmp(other.a), 
self.b.cmp(other.b) 

when theyre inside the block its 
self.a.icmp(&block, other.a) or 
block.cmp(handle, k) 

its gross a bit how block has to infect every function signature, whatever i guess. 
i dont think these methods belong on block though, they belong on handle.

I guess the question is 

## Does a composed handle contain its subtypes handles or a different means

a composite handle can either just store handles for all its fields, or it can provide functions like
view_a(), view_b() and use those for comparison against T. 
In the latter case its basically RLE, stores a base ptr
the views need a len()...
 
nah this is ugly and stupid. 

free will have to just reuse heap_size() on itself to know how much to free... but if the first value is inlined... we cant assume the first field is on the heap even if it could be. 
so heap_ptr() has to be a field on Handle, returning an Option<FatH<T>>. 
the 'base' is just the ptr to the first heap stored field in the handle. 

so Handle needs a trait too 

trait Handle<E> {
    type View;
    fn len(&self) -> u16
    fn ptr(&self) -> Option<H<E>>
    fn preview(&self) -> Self::View
}

then when a composite type impls handle on its handle, ptr gathers up the ptrs of its fields, 
filters for the ones that are some, sums those and thats its heap size.

when it wants its base ptr, it does the same thing but takes the first some.

actually does handle have to exist, or can archive just enforce that its members are also archive? 

composite types need those fns too , theyre just simpler on primitive types. 

So settling on composed handles contain handles of primitive types. 

## The Allocator Free-list type structure
log(n) lookup by size
composite handles free once
exclusive pointers dont mutably alias.

shit. 
If each handle owns a continuous block that its children reside in...no. 
free continuous? 
i dont want a struct to have to do 'free' for each field, i want it to do it once and have the whole allocation be continuous. 
a base pointer is necessary isnt it?
if our min is 6 and we ask for 9, it should give us 12 because the trailing 3 is unusable and doesnt fit in the free-list or free-tree. so then, we cant calculate the heap len from the len of the constituent elements. 
we can store the allocation len on the heap though. 
have it be a 2 byte prefix before the data, thats pointed at by H<T>. 

so with that length prefix, FatH<T> and FatS<T> are just types, they dont store the length. All allocations have to be prefixed with the length of the allocation. 

why does the stack have to contain that actually? Theres no stack minimum size. 
actually then, theres no point in FatH<T> at all anymore right? The handle just stores its len, whereas the heap prefix stores the byte capacity. 

the stack is dense, so no prefixes. 
FatS<T> storing capacity is fine id say. 
then  it can be used for reallocation more easily.

So then, an archive type queries itself for how much heap space it needs, we alloc that amount, get a base ptr back. 

all the fields within it now store relative pointers, a different type which cant be used for dropping and freeing, and require the base ptr + block to deref. 

Note - im making a bit of an assumption of immutability of the stored heap data here. 

Rel<T> , H, S<T>,

struct CompositeHandle {
    base : H,
    str_a : StrHandle // { len,  Rel<u8> }
    str_b : StrHandle 
}

come to think of it, isnt the benefit of inlining heavily mitigated by the access pattern? Everything's close together, not scattered across pages. may as well fit more in by halving the size to 4 no?
if i wanted it tight i could do a 2 character prefix, thatd be something...

so what does that really buy me tho, not being able to free individual fields out of a struct? 
I dont think thats worth it, handles would already have to get moved out for free, which cant be done from a reference, so Rel<T> dies, we stick with just H<T>. not like Rel is smaller. 

well actually , deref relative has to be done right? 
H points to something with a prefix, Rel<T> points to something inside another allocation, they are kinda distinct. 

thatd be another type of handle. dont like it. 

it does save space though. if everything shares 1 allocation. less prefixes.

so thatd make it 

trait Archive {
    type Handle
    type RelHandle
    type View
    ...
}

The composite types use the T's relhandle instead of its handle.
Handle for composed types contains a base_ptr : H<T>, and each field is whatever their relhandle is. 

ugh, fine. 

each heap allocation is 2 bytes + len.
each relhandle is again 2 bytes, plus possibly a len and a cap, leave that for different types tho.
Array<T> is just Rel + Len, Vec<T> is Rel + Len + Cap  

## OK free tree

adjacent free slots need to be joinable
we need to be able to find a well sized slot in Log(Free) time
so if each slot starts out as
[len,prev,next]| [LEN ZERO BYTES]

actually, i know the max size is u16::MAX, or Block.size()
How about we just construct an appropriately sized tail. 
if our blocks size is say, 1024, log2(1024/2) = 9, so our tail has 9 list 'heads'.
each is an Option<nonzerou16> pointing to a node in a freelist.
We know the length of the free slot by which list it was part of. 
Our minimum heap alloc size is now 2 bytes, each entry just stores 'next'. 
When we free something, we get the min log2(heap_size) , and drop it at the head of the appropriate slot, O(1). 

So, since theres no prefixes, a handle has to know its heap size again, but not the exact number of bytes - we assume thats just the size rounded up to a power of 2. 

so the base pointer now needs to store its heap capacity. faster than iterating through its fields.
and if rel is a separate type anyway, H<T> instead becomes H{ptr,cap}, O(1) free and O(1) alloc, with the potential to go down to 50% waste. 

oh also, the cap is in 'words' , which is 2 bytes for a block, since thats the minimum heap allocation size anyway. also we dont need to spend space on prefixes. 

so block anatomy : 

HEADER : [stack, heap, cap, ptr]
STACK
HEAP
TAIL [Option<nonzerou16> ; Log2(cap/word_size)]

then H<T> (the base ptr type) becomes
{cap, ptr}
A string handle may store len in addition to cap, making it 6 bytes. 
If i move the cap back to the heap, the min allocation becomes 4 bytes, but who cares, the handle structure gets much denser. 

So *live* nodes get 2 byte prefixes, but *free* nodes dont. a 2 byte free slot might be 4 bytes in total, 2 arent usable because they store the allocation size when its live, or the next slot when its not, and None / 0 when its the tail. 

one issue - the tail cant grow, itd throw off the relative offsets of all the H<T>... unless they factor in the tail size. 

Lets just preset the tail size to 28 bytes then. 14 entries , since our minimum slot size is 4 bytes, thats the most slots we could fit in a block. 

so that makes allocating and freeing O(1), and keeps cap off the stack. 


# Summary of the below : 
applying ownership concepts to data held by block by bounding T on archive
handles gets split into S<T>, FatS<T>, H<T>, FatH<T> 
fat pointers point at arrays of T with a not-compile-time-constant length. 
All are exclusive pointers, they own the data they point at
alloc is crate pub, Archive types use it to implement their archive fn. 
unsafecell used to allow interior mutability of data stored in a block referenced by Exclusive Pointers.
anything that modifies the block header requires a &mut Block tho.
stack operations to merge S<T> and FatS<T> so long as theyre adjacent and T types match (So T: Any).
Everything in a block's heap is owned by something in the blocks stack, block.alloc not accessible to consumers, its used by T in its archive impl to make a handle and to free itself. 
Interface functions take &S<T> ,&mut S<T>, S<T> to leverage the borrow checker appropriately. 
Handles are manual drop, and they should never be unless its in block.free(handle).

# Reacquanting
Moved, have to reread, may as well review.

previous recollection : 
data types implement archive, which reallocates them into a blocks memory space
the archive function recursively allocates and frees a list of known data types, and a derive macro implements archive for types composed of archive types
    - how is that test done? 
padding has to be zero'd for archive types, to prevent data leakage
alignment and sizing has to be calculated too
a pointer S<T> or H<T> is given back, to either the heap or the stack
that pointer can be used to dereference a T from the block safely
the pointer should be consumed by free, which recursively frees the associated memory. 

i think right now the allocator just uses a free list for O(n) allocation
was considering a free-tree with a minimum alloc size of 8 bytes, using 2 byte 'words' - size, left, right. 

i have a concern about the write endurance tax of the system. 

maybe a bloom filter + index combo can be used to keep the entire index in memory, and only load blocks when necessary. 

## instincts before rereading
a cleaner interface for the allocator would be good. 
are the pointers all (pos,len)?

## rereading - 
handle yup all (pos,len)

### block.rs
block - why is there a max align? 
also it still stores a vec of holes and frees, thats not good. not zerocopy.
or well its a lazy option for holes at least, and the other one is test only.
88-90 needs an example for the code at the top of new, its non-obvious

from record is maybe not the best name - 
from_bytes is maybe better
i notice it allocs and copies.
copy_from_bytes maybe? 

grow's comments need to better explain the data movement thats happening.
had to read realloc's doc to know that it gives back null when the realloc is in place. 
descriptive names for the calculated offsets would go a ways towards readability, after reading ill have the ai ask me for names.

these block comments are hard to read, use formatting like bulletted lists to categorize information, 
and start new sentences on new lines...

im curious about testing different strategies for allocation / freelist handling, id like to make block generic over that to test some things out without having to copy paste a ton. 

### archive.rs
archive is mostly fine but i have ideas about the unergonomic ownership

basically the problem is that a pointer can be minted by one block and used by another. 
another is the way the stack grows and shrinks
maybe 2 S<T> can be 'conjoined' if theyre adjacent and the types match? 

then the stack just gives back T and the user can try conjoining them, as long as nothing else has 
been pushed onto the stack it should work, and the check keeps the user from accidentally including BS bytes into their stack arrays.

what if we follow this discipline : 
block stack owns refs to block heap
block owner owns refs to block stack
where does the block even return S<T>? 

basically anywhere something is inserted to the stack, it returns S<T>. 
S<T> itself is off+len. 
if it contained a ref to the block the block couldnt be mutated in the future. 
maybe with unsafecell? 
so then does popping the stack require the S<T> that points to the end of the stack, or the last thing put in? 
i suppose its interior mutability, the block allows itself to be mutated through S<T> and H<T> without itself requiring a &mut for those ops. 
H<T> access is safe because its only done internally...? somehow? 
S<T> access is only safe if one blocks S cant mutate anothers. 
So S<T> has to carry a &block, then the block ops take a & and guarantee it matches &Self and synchronization.
But that breaks S<T> on realloc. 
Which makes a block NOT sync + send right? 
if blocks take a uuid on creation, S<T> can contain that, and it can persist across reallocs.
its ugly but it should work right? Or maybe i can just generate one within the block. 

makes S<T> fat though. 
could this be done with lifetimes? 

I think S<T> should have a lifetime bound that makes sure that the block outlives it. 

S<T> and H<T> NOT being clone or copy makes it so that theyre exclusive pointers, so having the block
be an unsafe cell is ok right? 

### usage

block.archive returns a handle for T that internally stores H<T> right
or no actually block has no concept of archive
hmm

i think i also have to accept that S<T> and H<T> used on the wrong block are bad reads or UB or whatever, no alloc stores a fingerprint on the pointers it hands back

what would be nice is if there were a block version of various traits for doing stuff inline within the block. 

cmp key was an old example of that. 

can i borrow functionality from the borrow checker by impling functions like 

fn get(&block, &S<T>), 
fn set(&block, &mut S<T>), 
fn swap(&block, &mut S<T>, &mut S<T>), 
fn push(&mut block, T)->S<T> 
fn pop(&mut block, S<T>) -> T
fn concatenate(&block, S<A>, S<B>) -> S<A> //fails if theyre not adjacent or A!=B is different
// fn alloc(&mut block, T) -> H<T>
fn free(&mut block, H<T>), 

things that modify the header require &mut, individual elements though are owned by their exclusive ptr. 

or, we dont even allow alloc to outside consumers...
fn archive(&mut block, &T) -> T::Handle
fn delete(&mut block, T::Handle)
fn materialize(&block, &T::Handle) -> &T

archive internally uses alloc to save T types that heap alloc to the heap.
Handle contains the S<T>
useful for when a consumer like stack owns a stack array and wants to insert things to the heap but control where they end up in their stack array. 

handle has to be a manually dropped type so it isnt accidentally freed.

i guess my internal conflict is over this : 
is any T acceptable, or only T that are archive? 
because T has to be archive to enforce the invariant that H<T>'s are only referenced by items in the block's own stack. 

also how do we handle arrays in this? 
why overcomplicate it. 
right now all the exclusive ptrs contain len cuz why not. 
2 kinds should exist, slim ptrs and fat ptrs. 
Can they be represented as S<T> and S<(T,u16)> , H<T> and H<(T,u16)>? 
S<T> and FatS<T>, H<T> and FatH<T>. 
Or `Array<S<T>>` and `Array<H<T>>`?

### archive as a bound or not 
ok lets explore the 2 paths 
NOT: implementors freely heap allocate , may not even use stack. 
WITH : all pointers into heap live in block, but pointers into stack still live off block. 

NOT : implementors can define custom types and impl them into block
WITH : we define primitive types like arrays, strings, and rust's basic types, consumers use those. 

NOT : comparisons and operations are done by materializing the view and using the constructed type
WITH : comparisons and ops can be done by directly utilizing &S<T> with block as a carrier. 

does doing it *allow* me to do anything, what does it *dissallow*? 

i already have to use custom types that impl a trait to prevent non-zero-padded types so how much complexity am i really adding? 

if i have the guarantee i can treat &S<T> as an owned T, entirely self contained within this block, which is the point of the blocks in the first place. 

i think its overall a good guarantee to make, so i think ill move forward with archive as a bound.

rust's overall approach is 'leaks arent UB', but i think i'll have handles require manual drop afterall. 

so the stack needs

fn push_slice<T>(len) -> FatS<MaybeUninit<T>>
fn extend_slice<T>(FatS<T>, len) -> Result<FatS<T>,CapErr>
fn shrink_slice etc. 
fn stack_slice<T>(&FatS<T>) -> &[T::Handle]

MaybeUninit<T> probably needs a special impl to map to &[MaybeUninit<T::Handle>] instead of 
&[MaybeUninit<T>::Handle]

or maybe maybeuninit is against the 'zero padding' policy, we'd accidentally leak stuff potentially.

### S<T> as &T, Handle, View, etc. 
for supported inlining stuff, like comparison, we have InlineOrd or InlinePartialOrd
for unsupported stuff S<T> has to be made into a view (&block, S<T>) or materialized. 



# Review instructions after feedback

send checks out but block is definitely not sync, get rid of that impl, other things will use this crate besides stack and stacks.
discover holes is also pure overhead, the magic system is bad, get rid of it. 
instead the heap bottom should have a (len, next) indicating the distance to the next hole, and the size of the current hole. the one on the heap bottom has a len of 0 and points to the next hold made by removing an element. when there's no hole because nothing has been removed, next is 0 (past block end).

regarding stack, having to store a snapshot of the previous heap bottom for each allocation in the consuming structure seems like a leaky interface on block. 
i mean vec stores a len and a cap, maybe we're cheating a bit trying to only store (pos,len) in our handles. 

how about this - the H returned is always byte-len + pos. 
if a handle wants to store additional info - like the number of elements in a list - it does that itself, on the stack . 
a free list exists in the unallocated bytes of the heap - at the tail its just (next,len). next=0 if there's no free items, since 0 points to the end of the block.
we can also add a type parameter to S and H so theyre S<T,P>. 
if these types can only be constructed by the block and cant be forged, we have makeshift type safety, so a read should be able to guarantee alignment without exposing unsafe at the api right? 
regarding freeing - its O(free_slots) , since its a linked list insertion. 
Also makes it so the minimum heap allocation size is 2*Psize. 

the manual pad wipe - is it necessary to insert via a bitwise copy? Does rust's default move do that or would it skip the uninitialized padding bytes?

Does VecHandle's recursive release really need it? Why not just have a consumer read the slice and iterate over it? 

im standing by my point on the write_at. to be fair individual heap allocations are discrete and non overlapping , the borrow checker just cant see that. perhaps alloc_slice<T>(&[T]) -> H where H points to a &[H] on the heap? alloc slice makes the first slice alloc, then archives each T. 
If T's archive uses archive slice again then it just recurs down to the primtive types. 

clarify the pod world comment dont just give me feedback on my feedback. 

regarding the padding - padding P up to 8 bytes with Ptr defeats the point of it. 
just settle on a 2 byte u16 ptr type then, more or less the sweet spot anyway for page sizes. 
The later growable block type will have to live as a near verbatim copy using 8 byte ptrs. 
dont get ahead of yourself and make a macro to generate both.

regarding stuff like unit - make marker traits that guarantee T has no padding and is repr(c) 
then block::push<T : ZeroPad + ReprC> 
we impl them on the handles we make via derive fns and write ourselves.




# Review
## blocks.rs

fixing the block header size to 16 bytes is ... not strictly necessary ? It could be some other size couldnt it? 

hdr as an abbreviation of header is unnecessary.

ok so block holds the pointer , the first 16 bytes of the pointed-to region are the header.

gonna have to drill down into this one with further questions. 

wheres the stuff to load/save a block to a disk? or just serialize it i guess.

i dont like that it has to take a pass to build its allocator info, wasted time when we could 
keep that info inline in the block data and have it ready to go instantly. 

I think ideally block is just a pointer and phantom data.

POD world is unclear on block.push's comment.

## archive.rs
region and handle are poorly named - get_slice is better for region

handle.... tf? handles implicitly live on the stack i thought... i suppose its possible for a higher order one to live on the heap but still, this is just reading an item from a slice on the heap , thats not necessarily a handle is it? 
i wouldnt have this function exist. 

prefix64 should be str_prefix_64.

al.copy_from doesnt imo read explicitly as 'im allocating a slice', maybe alloc_slice would be clearer.

allocator has the same naming stuff, region and handle , should be updated

in general i think the 'internalize the indexing of a slice' isnt the allocators job, just return the &[T] or &[MaybeUninit<T>>] and let the caller mutate or ref it. 

VecH -> VecHandle, recursive allocation is good .

Question - i want to know more about the padding

## stack.rs

Unit<H> is maybe not the best name? 
good error handling
why are we pushing snap onto the stack? 
i can see using it if the allocation fails to rewind, but why store it even in the success case?

oh wait H is handle, i was reading it as heap ptr. still though, why store snap.
also manually placing zeroing the handle 0 bytes padding into the stack via stack_bytes_mut()? Weird, doesnt seem robust. 

if the block was 0 alloc'ed and we're pushing / removing the same H onto and from the stack, and rust
never writes padding, then it'll always already be 0 wont it? 

the to_record is ... not desireable, thats block's fault though. it should just be a vec::from parts, no copy necessary. 

## stacks.rs

is it actually save to impl send and sync for block? 
maybe for the case where theyre used in stacks because stacks wraps them in a rwlock, but that doesnt make block send and sync does it? 

this is a complex module, will have to go through it with a fine toothed comb . 
lets do the rest first. 

# What must be done


## 0. Consider address newtypes
H<P> and S<P> are newtype wrappers over the intra block pointer type P. 
Since P is a byte address it may have to be wider than the A used by the structures that will live in block. 
If we're aiming for 4096 byte blocks, we'll need u16s. 
How these pointers are used is different - mainly, H is relative to the back of the block. 

xxxxxxhi

A H pointer to the last 2 would be (2,2) as (A,A) . Block.cap-H.0..Block.cap-H.0+H.1 is the region pointed to by H. 
Doing that makes sure we dont accidentally pass a stack pointer to the heap and break things.

A stack pointer is just the byte index into the stack. Idk if it should store len or not.

## 1. Create Block
Block<P> as a dual-front allocator over fixed size memory.
Block stores stack_len, heap_len, cap, ptr
cap is SIZE - padding - sizeof<Block<P>> bytes, so the serialized form with Block|padding|Data is exactly SIZE bytes

    block.stack_push(T)->Result<A>
    block.stack(A) -> &T
    block.stack_slice()[A..A] -> &[T]
    block.stack_shrink(Pos) //pops down to Pos, shrinking stack. assume pos..stack_len is already dropped.
    block.alloc::<T>::(len)->Result<H>
    block.heap(H) -> &[u8]
    block.free::<T>::(len)
    block.allocator(&mut self) -> Allocator

To grow a block the consumer would have to create a new one then copy the items over one at a time.
Actually a growable block is possible, but it would be built over Block, maybe BlockVec.  
Allocator is a restricted view of the block that only allows alloc.
it'll be used by archive instead of a &mut Vec<u8>

the block has to mind padding and alignment for all the types it stores, hence the fn level generics. 
it might need more of those actually, i only put them on the write methods.

i refer to block as store in later (previous chronologically) entries.

## 2. Consider Relptr
The connection between Block and its data has to be a relptr for Block to be serialized, since we don't know where itll end up when deserialized. 
Initially though it'll be born on the heap, so the Block struct has to be heap allocated as well and pinned, then the offset stored relative to the block structs current position.

or is it a waste? Can we just update that one pointer when deserializing it from a known padding based on T and size?
Do we need a pointer at allll idk i want opinions. 

## 3. Split Archive , RelOrd
Archive's single concern should be shoving K into a block. 
it doesnt need to require K to be ord, thats a concern of blockset etc.
cmp_key(&block, &handle, &K) -> Ord
have to keep in mind that handle can contain multiple H, for a complex type with multiple heap allocations. 
itd have to implement cmp key by going through each of its fields and cmp_key against K's field of the same name where each is also ICmp
the primitive types we implement it on wont have to do that though

## 4. Archive::Heap const bool
consider the future where we can derive impl archive on a struct where all the fields are also archive. 
The archive fn as it was

```rust 
    ///append k's heap bytes, return its handle. panics past a 4 GiB heap
    fn archive(k: &Self, heap: &mut Vec<u8>) -> Self::Handle;

    //example of a higher order archival - Vec<HeapType> needs to do this
    ///append k's heap bytes, return its handle. panics past a 4 GiB heap
    fn archive(k: &Self, alloc: &mut Allocator<P>) -> Self::Handle<H> {
        let names : Vec<H> = vec![];
        for name in self.names {
            names.push(allocator.alloc(name));
        }
        let nameptr = allocator.alloc(names);
        handle.names = nameptr;
    }
```

the question arises , do we need a separate trait for primitive types and secondary types?
maybe a const bool on T indiciating whether or not it heap allocates? 
maybe alloc_slice should exist to simplify the type stuff, since itll be doing size_of<T>(), a &[u8] is 16 bytes no matter what right? 
so if we do that then we branch on whether or not the type within V heap allocates
if it does we individually archive each one first, get H for each, then alloc for the Vec<H> and store that H in the handle.

## 5. The Archive derive Macro

### 5a Create Stack
Stack is the simplest form a structure utilizing a block can take - we can only push and pop, and cant mutate any elements.
push gives you back ID(BlockID,Address), it archives T and pushes it onto the end. 
If it doesnt have space, it returns an error. 

### 5b serialize stack to a file, then load it
    as said, save a stack to a .block file and load it.
    lets set the block size to 4096 bytes.

### 5c Manually create a few composite types, impl Archive on them
    ```rust 
    struct A {
        a : i32,
        b : f32,
        c : (i32,f32)
    }

    struct B {
        a : Vec<i32>,
        b : String
    }

    struct C {
        s : Vec<String>
        h : i32
    }

    struct D {
        a : A
        c : C,
    }
    ```
### 5d The Derive Macro
    take what the pattern reveals and make a derive impl for archive that works on all of them. 

### 5e. Create Stacks
stacks is a Vec<Option<Stack>>
if the last block doesnt have space it appends a new one.
once an item is in the block its immutable (for now).
stacks manages a view over a file storing an array of Stack. 
Stacks has a budget of blocks its allowed to keep in memory.
It tracks how many readers there are for each Option<Block>.
It doesn't operate in thread - A single thread owns the sync state which acts like a RWLock over all the 
blocks while operating in budget. It recieves requests and responds through a channel. 
The consumer doesnt see the channels, it just uses the stacks struct it was given which has the channels hard wired into it. 
Even if stacks is cloned, the single consumer is the thread owner so mpsc still works out.  
When stacks is created that thread is spawned, it lives until stacks is dropped. 

come up with some fair benchmarks to test its overhead and investigate performance issues and regressions. 

## 6. Port Blockset
this is likely parallelizable with 5, maybe make a worktree though and merge back after.
blockset should be ported to use Block.
Its mask should be a stack allocated buffer on the bottom, preallocated with enough space to mask cap of T. 
When blockset runs out of space, getting an error from grow/push/alloc on block, it should return the seek'ed position that K was going to go at,
and error.
The holder can choose to grow it or make a new one or split it or whatever. 
a constructor should be created that takes a block that already exists, and one that creates the block new. 
The one that builds onto an existing block will be used for skipset. 

Yk what, maybe the block should be created with a runtime max-capacity for block, and it auto grows up to that, growing the block.
So to control whether the block grows or not we just create it with a max capacity of our desired size. and if block is already that size itll never grow. 
of course the set within the block grows up until it hits the heap bottom or fills the block. 





# Summarizing the previous sections' conclusions

Store must exist
Allocator must exist as a bridge between the block and a Archive type's archive fn.
Relptrs must exist for the connection between the block header and the block data,
Consideration must be given to the padding in the blocks layout 
The heap, growing in reverse, requires a ptr type container HeapPtr(ptr,len).
The heap's alloc fn must be generic over some T where T : Sized - its allocating a slice of T so it can compute alignment and padding.
Archive does not have cmp_key, but handles and views are comparable
Archive doesnt take references to vecs, it takes an allocator, which is a mutable view of the blocks heap
the blocks mask must be capable of masking the entire contents of the block if heap.len were 0.


## Intended Operation

BlockSet, BlockMap, BlockBimap are good prototypes, and have a legitimate usecase.
The new structures will not be their consumers, but they will serve as a baseline. 
Lets call them BlockTable and BlockIndex.

```rust
    #[derive(Schema,Archive)]
    #[nonnull]
    pub struct MyTable {
        #[index] //an index file is created containing a map of name->row id
        name : Text,
        country : [char;2],
        age : u32,
        #[index nocopy] //the column is replaced by an address (BlockID, BlockAddr) to a position in the created index.
        children : SortedVec<ID>,
        weight : f32
    }

    fn main() {
        let mut table = MyTable::open("data/MyTable/");
        let mut cursor = table.children_idx().cursor(); //fields labeled index get a struct impl yielding the index
        let mut refs = cursor.range(&[ID(1)], &[ID(2)]); //an iter over everything that's first child is 1 
        let cum_wgt = refs.map(|id| table[id].weight()).sum()
        println!("{}", cum_wgt);
    }

    //alternatively

    #[derive(DBSchema)]
    struct DB {
        mytable : MyTable
    }

    fn main() {
        let db = BlockDB::<DB>::load("db/");
        let mut weight_sum = db.query<f32>(|db| {
            let table = db.mytable().read();
            let mut cursor = table.children_idx().cursor(); //fields labeled index get a struct impl yielding the index
            let mut refs = cursor.range(&[ID(1)], &[ID(2)]); //an iter over everything that's first child is 1 
            let cum_wgt = refs.map(|id| table[id].weight()).sum();
            return cum_wgt;
        });
        println!("{}", weight_sum);
    }

    //that approach sets up a database schema so we have a typesafe way to get tables
    //and lets db run on dedicated threads for caching efficiency, and in a io_uring enabled runtime. 
```

that doesnt really actually pertain to what we're doing right now much, now that ive written it. 
it does make the scale of the macros necessary to do something like this a bit clearer but regardless

Table : IDs are immutable, stable. 
Index : Refs are (BlockID,Address). 
Identifiers dont change - the block an item is in may change though. 

Both table and index will utilize Block
block is a fixed-byte-size datastructure that features a stack : [T] growing upward from 0 and a Heap growing downward from len.
Heap is referenced by HPtr(A,A). A block with size 12 with u8 A and storing a single key "hi" may look like 
[stack_len : 2, heap_len : 2, relptr : 0 | PAD | (2,2) x x x x 'h' 'i']
cap and pad are available as const fns derivable from size and T. 

store thus provides means of growth and access for the stack and heap - 
store.stack().push(T)->Result<A>
store.stack().push_buf<T>(len) -> Result<A,len>
store.stack()[A] -> &T
store.stack()[A..A] -> &[T]
store.heap().alloc::<T>::(len)->Result<HPtr>
store.heap()::<T>[HPtr] -> &[u8]
store.heap().free<T>(len)

it returns an err on alloc or push when it would cause stack_len + heap_len > SIZE

actually i reconsider making stack a Vec<T>, if we're doing the work to make heap work with alignment and different sized types, 
i think stack gets the same treatment.

then blockset can be built over it with minimal additional difficulty.
instead of the struct holding Vecs it holds a RelBox<Store> then ptrs into that store for mask and data. 
the caveat is that unlike alloc, stack.push requires T to be sized. 

im a little unsure on using A for the stack ptrs. mixes up with position. 
what if pos isnt a usize but instead we have Addr(A) and Pos(A) and Pos(A) derefs to usize whereas address A derefs to A. 

anyway just have to build an allocator for a fixed size block that manages padding and sizing and makes sure the stack and heap dont overlap, and does the relative
pointer math for the heap no biggie /s. 

once thats there blockset can be ported to use store.
also the relptr bit - there because the simplest way to do this i think is to have the allocation be SIZE-sizeof(StorageBlock).
Then we pin storage block, and write its relptr as the address given by the system allocator - pos of self. 
When we serialize the Storageblock we update the relptr to data to be 0, indicating its immediately after StorageBlock.

One concern i have is with stack realloc for resizing the allocation for a pointer. 
it should know when an item is the last i guess. 
i guess i just want to prevent confusion where we try to grow the mask that lies under the set.
or anything else growable for that matter. 
either mask and skiplist preallocate their maximum space consumption or i use the heap right? 
both are very precomptable. 
i can even link their sizes to SIZE and T so they double when and if the StorageBlock grows. 
cant do that if theyre on the heap. 
maybe instead of grow, we just make a new bigger block and push all the items into it with their new desired size and order. 

so BlockSet::new(size) {
    block = malloc(size);
    mask = mask::new::<T>(block, len);
}

as well as new_with an existing block for the skiplist consumer 
BlockSet::new_with(block) {
    mask = mask::new::<T>(block, len);
    data = block.push_buf::<MaybeUninit<T>>(2);
    let mut new = Box::new(BlockSet { fixed size stuff, block, mask, data })
    new.block.set_base(&self); //setup relptr
    return Pin::new(new);
}

doesnt it have to be pin? 
I havent messed with that but since blockset.block is a relptr i think blockset does need to be, hence why the box.  

## Structure

table<T>
1 .data file for blocks : [(Block<T>, [u8;SIZE-sizeof(Block<T>])]
we maintain a Vec<Option<Box...>> and set unloaded blocks to none. 
a T's ID is (BlockId,Addr) so items added to the block dont have a strictly +1 relation to the previous. 
a table is guaranteed to be append only so theres no deltas to apply.

index<K>
1 .index file for a blockset<(MinK,BlockID)>
1 .data file for blocks, loaded in ram as : Vec<Option<Box<BlockMultiMap<K,(BlockID,A)>>>> //k isnt unique, multiple rows per K
    if k is unique then instead its just a block map. 

Block {
    stack_len
    heap_len
    cap
    relptr
}

actually is there a point in not inlining block data into the block? The thing relptr points to. 
originally it was so we can alloc that separately , keep box on the stack. 
but doesnt Box(Block,BlockData)> basically just do that?
nah the point is so data can have a variable size without const generics. 

## RelOrd (settled on name)
secondary trait in addition to archive
rel_cmp(&self, &heap, &handle) -> Ordering
the derive macro of archive on complex types does not impl RelOrder, its not necessary for archive, since archive is also for slab-allocator style
tables. Its necessary for our primitive types so we impl it on them manually. 
A composite type could have it impled upon, then we could use a derive macro so long as the members of the composite type are also all RelOrder

# More General? 
maybe the stack vs heap analogy is going to far - really its a means of 2 growable regions coexisting non-overlapping in the same memory space.
the other way i can think of is striding - but that compromises on O(1) access or wasting space.
The heap needs proper allocation though - wait im a fuckin genius
The only things that reference a blocks heap are its own stack
So theoretically we could revive the leafblock pattern from long ago, where the heap was stored in order and sparse, and each stack item was (ptr,len)
so by scanning it we could find nonzero values of (b.ptr - a.ptr) - a.len
would certainly be faster for lookup - however, im tempted to just have O(BLOCK) removal and O(1) heap insert. 

that strategy though - idk how we could be generic over it. 

regarding our block
BLOCK<SIZE> { MASK } | PAD | STACK | HEAP
the entire thing should take SIZE bytes and be SIZE aligned.
size must be a power of 2. 
the size of the mask is precomputable - SIZE/sizeof(T) rounded up to a multiple of 64 then divided by 8, assuming no heap allocations for the 'worst case'.

i think i have to have STACK and HEAP be views.
To the compiler its gotta just be 
BLOCK<SIZE> { MASK[u64; <M/64>] } | [T;N]
where M is N/64 rounded up, N is precomputed.  
ill presume thats possible with macros because i want it to be lol.

limitations - 
- changing T renders the old file unsafe to load, padding bytes may become part of the struct so itll be corrupted.
- any item must not heap allocate more than sizeof T * N-1 bytes - a max size for our variable sized types.  

Store Trait Boundary 
trait Store<T,A> {
    fn stack(&self) -> &[MaybeUninit<T::HANDLE>]
    fn stack_mut(&mut self) -> &mut[MaybeUninit<T::HANDLE>]
    fn extend_stack(&mut self, cap) -> Result<OK, max_possible>; 
    fn heap(&self, ptr, len) -> &[u8]
    fn push_heap(&mut self, &[u8]) -> Result<OK, max_possible>; 
    fn pop_heap(&mut self, len) -> Result<OK, or err if len is too large>
    fn bytes(&self) -> &[u8]
}

issue - archive's handle needs a ptr to construct, we need to know insertion is possible before doing it.
block set cant just assume it can grow.
what if we do the heap push first, then feed into block.insert(handle, available capacity)
oh interesting, so blockset doesnt manage its own capacity. we tell it its capacity. 
or, no, hmm. there has to be feedback. 
i guess we can pass it max capacity? 

normally a vec stores ptr, len, cap
our store will be stacklen, heaplen, cap as A.


## Doublevec reappears?
im realizing this is maybe a specialization of something more generic? 

struct DoubleArray {
    front_len
    back_len
    cap
    ptr
}

impl DoubleArray<A,B> {
    front / front_mut(&mut self) -> FrontMut<'_, A>
    back / back_mut(&mut self) -> BackMut<'_, B>
    grow(self, amount) -> Self
    try_grow(self,amount) -> Result<Self>
}

struct Front { 
    &array // just a view
}

//impl traits for vec-like functionality. 
impl [Index, Slice, Iter] for struct Front {
}

and if manual grow is impled on array then we could use that to build a double vec over it. 
since its not inline though ptr would have to be a relptr?
eh not sure thats useful or necessary.

relptrs are a missing link i think, im just inlining because i dont have them i think.
and that gets me padding...

idk i should just be fine with fixed size blocks, its the only way the file is addressable. 
actually is that true? 

## Large Text?

the index stores (min, addr), since the blocks arent  in order it has to store addr. 
if addr isnt just +1 each time by width of block, but instead blocks...
can they do translator stuff to be growable? 
no screwing with the translator would put space between every block, or modify all addresses. 
itd be easier to just copy paste the block at the end and make it wider...
kinda stupid tho.
itd be better to store large byte strings by chunking them. 
rejected then. 


## Relptrs

how do i allocate it anyway?
how do i communicate that to the type system? 
I have to make the thing then communicate it right?
An i need them anyway for complex structures. 

i guess if its 
struct Relptr<T> {
    offset : usize
}

impl Relptr {
    fn dref(&self, base: usize) {
        *((base + self.offset as *T] ;//T
    }
}

so then for block serialization, deserialization is certainly zero copy but serialization cant be... the first alloc the OS gives is isnt gonna be relative. 
but we can make it relative. 
just have to update the ptr when we save the block. 
which  means when archiving, we manually add padding after the struct header so the items are properly aligned when we load it. 

## Complex Archive Types

handle currently works for simple types - 1 heap allocation per handle. 
but the trait needs a split up. 
either we do individual ptrs for each item in the handle, or the handle points to one continuous allocation and inside we have subslices. 
idk if theres any benefit to putting them all in one then storing sub-pointers. just more arithmetic to screw up.

if we were to order the heap there'd be a point. itd let us move the whole allocation at once. 
but how ... do we handle this. 
we dont need a vec of ptrs... this is very literally rkyv's archive trait.
except we're splitting the archived data into 2 parts - heap and stack. 
so the function that builds the handle needs access to the allocator. 
it needs to 'push' each vlen data onto it and get a pointer back then store that into the handle. 
the pointers in the handle though arent relptrs, theyre BHeap (BlockHeap) pointers. 

I kinda dislike how the archive trait is lifetime blind of the block... idk what to do with that though.
maybe some phantom covariant or something...

maybe instead of taking &[u8] as the arg for heap, we take &BHeap so the offset cant get messed up. 

## Handle
I think the reason i hesitate about handle is because its combining cmp_key in. 
id rather another trait exist , or a set of traits, for wrapping Ord or Add or whatever other functinality that take &other to instead do
(&Ablock, Relptr<A>, &BBlock, Relptr<B>)

archive should be about archiving, a separate family of traits can exist doing std library things in block space. 
i mean really a 'handle' is relative to the block its in, its identified uniquely by an index of the block's stack, which also provides the base ptr. 

perhaps it should be built atop an 'allocator' , the archive fn uses the allocator to request space, gets a ptr for the amount it wants (or err and bail)
then shoves its bytes into there, and if theres multiple fields the function alters the offset manually for each that it stores into handle. 
but THOSE might need padding right?
so i need to distinguish between primitive types (bool, byte, int, str, date) and secondary types - Vec<T>
each should know its size and alignment. 
so archive needs a function to compute the size of the heap allocation needed to factor in the padding between variable length fields. 

for example 
```rust 
#[derive(Archive)]
struct customer {
    name : String,
    cards : Vec<usize>
}
```

cards needs to be 8 byte aligned, if name's len isnt a multiple of 8 , it wont be with a naieve dump of the bytes if they come after name. needs padding.
alternatively, we let the allocator handle padding, and have each alloc<T>(len) handle the padding.  

i think thats kinda nice actually, it makes Vec<Vec<usize>> easier, and makes the derive impl code simpler. 
we just archive the inner vecs first, building an outer vec of BHeap pointers, then alloc space for that. 

## Trait Changes

cmp_key exists as a bridge between the archived type and the native type.
2 archived handles are technically not comparable, maybe their views are but not the handles. 
what if view.cmp(K) exists
then we just bound the View as a GAT. 
Block provides a fn view that takes an index, gets the handle, and uses it to provide the view. 
We dont want to go through the trouble of building a new data type from the handle. 
view is a transformation.
it maps the relative pointer stored in the handle to an absolute pointer, relative to the base of the block its in. 

what if handles are comparable, but we add a 4th meaning. lt, gt, eq, peq for partially equal. 
peq means that the 2 need a deeper comparison.

if that happens we build the view type, and compare K::as_view() against K::view(&Handle, heap : Heap)


## Constraints
So if this is to become a database table or index, then a block type has to exist that drops the bound K::Ord. 
its a bonus for a block that just wants the heap management without bothering to order its contents.
Then additional indexes can live alongside it. 
I was also thinking earlier - sorting is great and all, but only for 1D data. 
next/prev both imply a position on a number line that can advance or retreat. 
a higher order index could just provide 'nearby'. each item stores the closest other items to it. 
you have to store a list of the addresses youve visited though, but that can be O(1) with a hashset. 

also, the 'blocks' portion of the arena, the continuous memory storing an array of fixed size blocks. 
for an index, has to exist an index above that which stores a copy of the minimum element of each block.
thats necessary even if the block is unordered, because not every block stores the same number of items. 
min(k) for a table where the K is the primary key (ie just a row number) is still needed assuming the data type needs any heap storage.
a fast path can exist if it doesnt, that can be const bool on the archive trait impl.

that raises another point tho- in the BlockTable min K isnt correct. we dont care about copying the first item, we need the row number. 
we can potentially have a block table where indexed columns are instead just stored as an address to the index. 

if tables map to folders, we can put a definition.hash file in there so they cant be opened with a wrong schema by accident. 

the confusion between block address and arena address is annoying, lets call them block_id and address respectively. 

## Table Constraint - Need Side Files for Mutable Heap Types

idea first - fields that update frequently should probably be indexed nocopy in the table, otherwise theyll apply heap pressure
actually if we want 'blockid,addr' to be the stable immutable handle by which a table row is identified, we cant allow heap allocated values on the table to change unless theyre stored in a side-file. 
we'd need a different type - IString to allow block local heap allocation. since it would never be able to change. 
mutable heap allocated types require a side file - if the update is larger than the original in an already full block there's nothing we can do. 
lets call that a .heap file - not blocks, just a big slab allocated region. 

regarding allocators, i was thinking a freelist on the heap might be helpful. (next,len) as at the heap bottom , where len is the number of bytes in this free region. if A >= size, no free space, have to lower the heaps bottom. 


# Array Block Convo

not many tokens left today so no implementation, but im considering how the serializable block arena could be layed out.

blockset stores deltas, mask, heap, and data - those are its allocations.

if each block in the arena is a fixed size allocation, mask becomes fixed size.
deltas can be taken out since the arena can own it, and prevent modification wholesale until deltas is used.
heap and data though - i think those need to take on the behavior of an ordinary memory space. heap grows down, stack grows up, when they meet neither can grow.

its gotta be inline though. im thinking we just store data=[u8;SIZE] , then have fns .stack(&self)->&[MaybeUninit<T::Handle>] and .heap(addr,len)->&[u8] with alloc and grow_stack both increasing their
portion by some amount, refusing when they meet or ask beyond the capacity.

we need some custom Store trait that facilitates all this in a way that lets the blocks be generic over it.
a pure memory one could actually just be different vecs,
a mem mappable one could do the usual trick of offsetting heap ptrs from the ptr::MAX() , so store.stack(ptr,len)->data[ptr..ptr+len] , store.heap(ptr,len) =
store.data[store.data.len()-(ptr::MAX()-ptr).. that + len), and data can grow by moving the heap allocated section to the new back.
a fixed size one skips the offset trick and refuses when it runs out of space.

so archive needs to support a bit of functionality - mainly getting the size of the heap allocation before archiving it.

# Array Block
the composition piece for arenaset (blockblock?)
split construction : 
colname.index
colname.data

correspond to 
Arena
Vec<BlockData>

struct ArenaDeltas ; //can express that a key moved across blocks, shared between blocks. 

struct Arena { 
    skip : SkipMap<T,BlockHeader<T>,u32>
    deltas : ArenaDeltas //shared reusable memory for updates between all blocks, blocks get a bool dirty guard instead. 
}

struct BlockHeader<T,BA,SIZE> {
    data_addr : u32,
    len : BA, //num bytes occupied in block
    rev : bool,
    block : Option<Box<BlockData<T,SIZE>> 
}

struct BlockData<T,BA,SIZE> {
    translator : Translator<BA> 
    prev_pos :  BA
    streak :    BA
    avg_pos :   BA
    epoch : u8
    mask : [u64; SIZE/64] // could be made smaller if we know T::HANDLES size, only need as many bits as handles fit in the block . 

    stack_len : BA
    heap_len :  BA
    data : [u8 ; SIZE]
}

we need a vec alternative - a miniaturized program memory space with a fixed size
stack and heap grow until heap_len + stack_len*sizeof(T::Handle) >= SIZE
the heap grows downwards from the top of the memory space, the stack grows up from the bottom

the contents of data is heap and data from blockset both sharing the same memory space. 

i think we need a unifying store trait that supports 
alloc(len) -> &mut [u8]
grow_stack(amt)
free(BA,BA)

actually thats just an allocator, maybe we can get one and plug it into both the heap and stack vecs we already use. 
only slight complication is that the heap needs to grow backwards. 

also block needs to be sensitive to errors from the vec too now, it will refuse once the block is full which isnt at a fixed number of items 
but depends on the size of the heap allocations of those items too. 
so we have to check their size before even trying to insert them. 


# A simpler heuristic? 

Consider the cost of an operation as number of items moved + number of deltas generated. 
A reversal is equal cost to moving a single space from len to 0 if we update offset via prepend, otherwise the latter is twice the cost. 
if we're already moving an item, we may as well correct any dense regions on the way. 
if we bank (distance/2) , then next time theres a big bank itll only look half as far and bank half as much. 

if we factor in 'complexity' as the number of individual slides (regardless of the slide length)
items moved + num slides + num deltas
so for an item say 10 away from the back...lemme draw this 
oxoxoxoxoxxxxxvxxxxxxxxxx
say we're looking at v. 
say our threshold for banking is 0.
once we've looked 5 away, we find a slot to the left, but we want 2 spots at least. 
keep looking, 7 away, 2 spots but we want 3
9 away , 3 spots but we want 4, etc. 

## Front banking
say we have a block with len 192, we bank 32 free slots from the tail to pos 32. 
whats the cheaper delta? 
offset increases by 1 and 0..32 addresses shift left 32
or leave offset as is and 32..192 addresses shift right 1

## Free space cheaper than distributed space
1 delta to move adjacent free slots,  n deltas to move n strided free slots. 
maybe we shouldnt be gathering. 
maybe we just set a threshold for finding a single free slot and once we cant, we both bank and redistribute. 
maybe we can use our skip list to find free space. 

its tricky that
xoxoxoxov is twice as hard to gather as
ooooxxxxv

both of those would read as the same - 4 empty and 4 taken
maybe a quick mask op to check adjacency - (word & word>>1).count_ones() ? 
gather could be wired to prefer cheaper space. 
if our 'near' threshold is say, 32, and once its exhausted we gather for a bank_rebalance
we're looking for the cheapest way we can get (distance/2) slots + dense-region/2. 
once cost exceeds len, its cheaper to grow_rotate. 

so cost can roughly be calculated as 
let cost = 65; //min cost to rebalance a 32 region is 32 updates + 32 moves + 1 delta (recording dense -> strided fill is trivial)
let want = 32; //min dense region size / 2 or * 1-(target-density) + distance/2, im saying 1/2 density for now, grows until the first found free space, or maybe till region density falls below 'high' (5/6 rn). 
let distance = 16;
let grow_cost = self.len();
loop {
    let rword = mask.word[ (pos+distance) >> 6 ]
    let lword = mask.word[ (pos-distance) >> 6 ]
    rword_free = rword.count_zeroes();
    rword_slides = rword^(rword>>1);
    //same for lword
} 


so within the near bounds - find slot and slide 1 at a time .
past that (meaning everything in near bounds was dense) - look outward for the minimum cost set of words to take space from.
a words cost is how many live elements live between spot and it, plus the number of 'edges' or crossings in it.
'want' increases at 1x the word's one count until we hit the edge of the dense region, then it increases by half - thats the bank half distance + enough to rebalance the dense region.

im imagining it could go like this :
many inserts in a region near the head cause a dense region 32 wide. 
its want is 32 to rebalance, plus 1/2 of the number of slots scanned from slot (so min 16).  

if the block is uniformly 50% full, itll search for... well , all the way to the end. 
it cant find more than 32 slots a word and thats what want increases by so itll make it all the way to the tail,
then move len/2 + 32 slots from the tail to the head. 
its important that it doesnt stop taking from the tail after just 32 slots - thatd end up being a whole block gather just for a 32 wide rebalance, when otherwise it can be a single O(len) move + translator offset.
so i guess we stop when cost exceeds 2*len? 
actually the cost of grow_rotate is only O(occupied). 
strictly less than len, so prepend is always more expensive if it has to search all the way to the tail.
if we have a resevoir at the midpoint, moving half of it would be O(occupancy/2) moves plus occupancy/2 updates. The slide is just (distance,from,to). 
reversal though - thats O(occupied) and 1 translator bit as well. 
What if in reversal, we just pad the back first with 32 free slots before reversing? 
That way if they all get used up its a indicator we shouldnt have. 

the size of the dense region hints that we need more consecutive free space
we insert in the middle of that banked free block and that helps with our append/prepend - only middle insert on a bank tho, otherwise its adjacent to prev/next.
the free region should be furthest-hole/2 wide.  
we also rebalance the region - requiring dense-region free slots. 

we preferentially take from words which have few live elements.
the cost of a word is the number of live elements between it and slot, plus the number of crossings within it. 
we scan until either cost grows past len - at which point we reverse or grow depending on spot - 
or we reach a point where even if the next word were empty its cost would still be higher to move than what we've found so far, or want is met. 
or we could keep it simple, track the distance till want is met and scan till the prior conditions or twice that .

yk what fuck it, 
dense region = bank and rebalance.
forget borrowing.
bank discovers the width of the dense region centered on spot, gathers space, then distributes it within that region, placing k in the middle of the sparse area. 
the bigger the dense region the sparser we make it. 
we take from neighbors even if theyre fairly dense already. 

id like a rebalancing algorithm that doesnt put items at an even stride, but instead does something gaussian-like. 

maybe we always insert by subdividing a gap. thats how random can reclaim free-chunks. 
then we also always bank, proportional to the distance to the first found free slot. 
set our bank factor to free stride perhaps, so want = dist_to_first_hole / FREE_STRIDE
they dont rebalance, we just drop em between prev and next, then put the new item in the middle of the gap.

reversal? 
how about this : if in the search for a free space its cheaper to reverse the array and pull from the front than to gather the spaces or grow, do that. 
costs : 
 
reversal = 
ok how about this
each element has been copied log2(len) times for growing
so for a O(n) reversal to be worth it, the average position has to be in the first log2(len) positions. 
or just pos_sum < occ*log2(len)
gather = 2 * live_moved * occupied


# Reversed translator math

i think a previous agent that wrote those just got confused, the math isnt too tricky, just have to keep in mind that if len > midpoint then we cant preserve any ordering while
rotating because the high addresses get mixed in with the low. its still useful though if we can just split the block at midpoint then rotate - all the 'mixed in' other half's items are empty. for
efficiency's sake we do it in one step.

work through it in 3 bits , 0,1,2,3,4,5,6,7 rotated left becomes 0,2,4,6,1,3,5,7 right? 
offset by 4 and its 1,3,5,7,0,2,4,6 . 
rotate again and its 2,6,3,7,0,4,1,5 . relative ordering not preserved !

however 1,3,5,7 can actually derotate and map into their natural positions, and offset goes to 0. new left block is 0,1,2,3,4,5,6,7
same for the right block.

if the translator's reversed then we have 0,7,6,5,4,3,2,1

ordinarily translator formulas are 
p2a : (offset+pos) rl rot
a2p : addr rr rot + offset

reversed is
p2a : (offset-pos) rl rot
a2p : offset - (addr rr rot)

reversed with 1 rot is 
addrs = [0,7,5,3,1,6,4,2]
with 1 rot and 4 offset 
addrs = [1,6,4,2,0,7,5,3]
seems to still work fine. 

2 rot and 4 offset : 
[2,6,3,7,0,4,1,5]  - ordering from rot 1 not maintained. 
or rather, when our prime sequence 0..8 rotated, we had a wrap point every 4
when we rotate again, we wrap every 2. 
at rotation 3, its identity. 

a twice rotated unoffset sequence is [0,4,1,5,2,6,3,7] 

what if offset is 6 instead of 4? 
[3,7,0,4,1,5,2,6] 
doesnt really matter .

so just to get them in one place our sequences are 
rl0 [0,1,2,3,4,5,6,7]
rl1 [0,2,4,6,1,3,5,7]
rl2 [0,4,1,5,2,6,3,7]
rl3 [0,1,2,3,4,5,6,7]

and reversed 
rl0 [0,7,6,5,4,3,2,1]
rl1 [0,7,5,3,1,6,4,2]
rl2 [0,7,3,6,2,5,1,4]
rl3 [0,7,6,5,4,3,2,1]

from that its pretty plain to see that a rotation right puts space between elements that were adjacent previously by borrowing space from the top half of the addresses. 
meanwhile a left rotation takes elements that were 1 apart and makes them adjacent, evens in the left odds in the right. 

consider though rl 0 off 2 to rl 2 
r0 [6,5,4,3,2,1,0,7]
r2 [3,6,2,5,1,4,0,7]

normally a rotation right puts elements between but preserves ordering, but in this case 3 went from the rightmost to the leftmost.
even if we assume [2,1,0,7] were empty space, the rotation doesnt work.
a fix would be to offset such that 3 ends up back on the right - we'd want 6 to be the first element so offset becomes (off-0) rl 2 = 6 , off-0 = 5 , off=5
so thats one approach - recalculate offset for the new left half and right half. 

i guess for the left half the ideal is 'preserve address of phys 0 by recalculating offset'. 
of course with that, len must be <= midpoint, otherwise its impossible. 
for a reversed block the math is 
p2a(0) = addr of 0
new_off - (addr rr new_rot) = 0
new off = addr rr new_rot

applying that to the case from earlier : 
p2a(0) = 6, new_rot = 2
6 rr 2 = 5
ez

lemme see if the trick words regardless of rev

r0 off2 [2,3,4,5,6,7,0,1]
to
r2 off? [2,6,3,7,0,4,1,5]

p2a(0) = 2
2 rr 2 = 4
p2a : (offset+pos) rl rot
p2a(0) = 4 + 0 rl 2 = 2. 
nice!

so in practice, i think this should be done whenever we rotate. 
idk exactly when its necessary, but it certainly never hurts. 

when splitting, if we split exactly at the midpoint we should never have a problem. 
actually does this work for the right half? 
and does it work if we're splitting at arbitrary locations?


r0 off2 [2,3,4,5,6,7,0,1]
lets say we're splitting at 3, so [5,6,7,0,1] are going to the new right half.
instead of using 0 for p2a we use the split point 3
p2a(3) = 5
5 rr 2 = 6 rr 1 = 3
so new offset is 3
a2p(5) = 5 rr 2 + 3 = 6? no good. 
p2a(0) = 5 + 3 rl 2 = 0, no good. 

ok we rederive it i guess
a2p(5) = 
0 = addr rr rot + offset = 
5 rr 2 + off = 0 =>
3 + off = 0 => 
off = 5 

p2a(0) with r2 off2 = (3+pos) rl 2 = 3 rl 2 = 5
ok cool . 

so why didnt the first formula work? 
i think the simplication with pos=0 threw things off
the correct complete formula is 

new.a2p(old.p2a(at)) = 0 

p2a : (offset+pos) rl rot
a2p : addr rr rot + offset

%8 : 0 = (old.offset + at) rl old.rot rr new.rot + new.offset
new.offset = - ((old.offset + at) rl old.rot rr new.rot)
= - ((2 + 3) rl 0 rr 2) = -3 = 5

also since i presume we're growing, not shrinking, new_rot = old_rot - 1 % 3 ( in 8 bit at least). 

that formula should work for both the right and left halves its just simplified in the left halves case. 
rather than restricting when a block can rotate without altering offset, offset should always be recalculated, the only limitation for an in-place rotation is that len < MIDPOINT. 
the 'derotation' i observed before also was just that %3 coming into play - its not something we should normally bank on. 

# Deltas
up till now deltas has been something supplied by the consumer - but its a necessary part of the block's state. 
i think we make it a part of the block, and provide it by a call to fn deltas(&mut self) -> &mut Deltas. 
When deltas iter exhausts or its otherwise used up, it sets its state to empty. 
with that, deltas can store a &self right, like iter(). 
with that maybe we can avoid some allocations? 

# Runs Optimization
1. i want runs 'hot point' to naturally migrate towards an end, either 0 or len, by bumping.

  say we bank 10 slots after sequential insertions in the middle of a block. do the 10 go at 32..42, 22..32, or 27..37? if theyre monotonically increasing, we want the prev element to be on the left of
  the gap, likewise if theyre monotonically decreasing we want the greater element on the right of the gap. when bsearching i believe we look for the first item gt K and place the item to the left of it
  right? thats ideal for decreasing runs, but suboptimal for increasing runs. also since we can go to the tail for free space, i think all runs will eventually migrate right... could be wrong though.

  instead if we place an item in the middle of the gap between lt and gt, then we get log(bank) free inserts regardless of run direction, then cheap ones after that, with more sparsity on the left if
  the series is increasing and on the right if its decreasing. or, we only slap the new K in the middle when we bank, afterward we go back to 'insert after prev', which gets us bank/2 free slots and bank/2 slots at bank/2. 

  even better - this avoids spuriously breaking our streak, so long as the free space is roughly centered on the position we wanted to make space at. 

  one thing we can do - when doing a far-run for a bank (not a balance, no point), 0 also counts as a location we can get space from - by shoving items from the blocks low slots to the prev blocks high
  slots, or by creating a previous block otherwise. Those items would've already had to be repointed if they shifted via a delta anyway, and the computer doesnt care how far away the location we're
  copying them to is. Better if its not overlapping actually right?

  we want the 'hot end' of the run to end up at the edge of a block. so if we're on a streak and we need space, bank, making space from the nearest end. 
  
  how about this - while we're on a streak, we keep a signed sum of pos-prev. when the streak ends we set it to 0. 
  that way we can figure out the direction of runs. 

  if we're not on a run, we dont bump.
  the block just says it wants to bump off some items between K and an end, the arena decides if thats a split or a bump to a existing block.
  the cost - O(neighbor len)  if the insert direction is a mismatch for the neighbor's direction.
  ie bumping right when the right neighbor is an append block. it can eat the repoints by offsetting the translator but its still a O(len) slide. 
  conversely bumping left when the neighbor is append or bumping right when the neighbor is prepend are cheap and fine. 
  In the off-strategy case, we just make a new block for the bumped items instead. 

  i actually think measuring the average or sq avg pos-prev may be more informative than the block variance.
  maybe we dont need to store block variance but instead refute a random hypothesis. presume the variance from len and if avg is 2 sigma off from it in the wrong direction reverse.
  would have to test that for spurious reversals though. 



# Block Arena
Denser = better at lookup, which ironically makes insertion faster to an extent. 
Random really likes space to be evenly distributed though. 
How do i break 1 big block up into many little blocks...

Max cap = 256
The block arena is a linked list bottom with a skip list over it.
The linked list lives in a vec. 

So our arena has a Vec<ArenaBlock> where Arena block has min() and max() K.
So if the block::A is u8, blocks cap is 256. if its a u16 their cap is 65536. etc. 
Lets call that the arena address and the block address - AA and BA, where BA is the one with the familiar translator bits. 
Actually we dont need the 'max' do we , just the min. 
But the blocks arent ordered in the arena, each points to its next but their index doesnt imply ordering. 
Its best if the skip list is dense and in order though so i guess it stores (k, AA)
A full identifying address then for a key is (AA,BA). 

the intent for later is that individual blocks can be kept unloaded and on disk - just their arena block representation with that blocks min K stored in the arena. 
but since K's are stored in the block, the handle alone cant be enough to compare them against a query key, so they need to be cloned. 
also of course when the min of a block changes it needs to update the arena. 
i suppose we can just check the first value in the block before and after. 

We're gaining an additional lever for control that the blocks dont pull on their own - splitting and bumping. 
Try insert has to be made on skipset and thus on blockset - when insertion fails on a block, due to capacity exhaustion (cant grow, cant rebalance, 100% occupancy...)
we put a new free block at the end of the arena, dump items into it according to the insertion placement, and splice it into the linked list and skip list. 


# Gather Heuristic 
gather n proportional to distance has an issue - it causes deserts to form of barren regions with no live items. adjacent free slots are useless, and huge dense islands make finding free space and moving it to where its needed expensive.

ideas
- water leveling - find a way to keep regional density uniform
    - if one word has more zeros than another it steals some and distributes them? only if the difference is beyond some threshold.
    - it does probably help perf for items to be closer to the start of a skip-stride 
    - when moving a none, the only closed form feedback we give is a single none-stride. probably worth 1 'balance' op periodically for a word to keep the average insertion simple. 
    - perhaps if a single 'word's occupancy exceeds our early growth threshold it will steal from neighbors, which in turn do the same?
    - that one could be done in a close form with a copy of the mask word before rank-rebalancing. 
    - low occupancy blocks steal items then? 
- words as mini blocks? 
    - store a vec<Translator> and do adaptation on a word by word basis.
    - only works if we never move a block. we only append blocks then reuse the least significant bits as an in-mini-block address.
    - skip list stops functioning in its current form, would need to become an actual list.  

maybe a combination of both? 
1. look for space in-word
    - brick mask? 2 overlapping words per region? would it be faster? 
        - nearest queries choose appropriate mask up front and can look further without changing words. 
        - iteration just skip counts words, shouldnt really be slower. 
        - more upkeep setting bits tho
        - nah
2. if word density is high relative to neighbors, bump items over. 
3. if both neighbors density is also too high, rebalance region.
    - balancing op 
        - choose a free-stride to hit target density for a word/words.
        - there should be hysterisis here - the whole collection will grow once it hits grow_threshold, so balance_threshold should be higher than it so we dont waste time doing it. 
        - start scanning, for each word count ones. 
            - continue scanning words until the region scanned has an average density <= total density. 
            - rebalance the region with a stride that approximates density and is greater than density. 
            - delta can be represented as from,to,free-stride.
            - after rebalance region follows a repeating pattern of xx_xx_xx_ (free-stride=3 example for density < 66%). 

Say the we decide on a ratio, FreeRatio = 3/4
High then is 1 - (1 - (FREE_RATIO) / 2) = 7/8
Low is 7/16
none-stride is 2/(1-Free_Ratio)

So in our free-search
look for any space within word ?
else If either neighbor density < High, borrow space
else Search region (both directions) until total scanned region density <= FREE_RATIO
if range span grows to 1/2 len just grow_rotate and go from the top. 
else balance region with minimum stride to achieve density.  

conversely when removing items, if density falls below LOW, borrow live items from neighboring blocks. 
not gonna type it out bc idc that much but its the mirror pattern of insert. 

should be possible to express a delta for this in closed form, the one alloc we need is a Vec<Mask Word>. If mask supported slicing and copy construction the new delta could just store a mask thats a clone of the region, and use its iter to get the positions of each moved item's from. 'to' can be calculated from a counter within the iterator and the none-stride. 




## Trivial todos
- investigate mask perf at u32 and u128
    - result : theyre bad
- remove for skipset


# Treeblock
ideas first
1. is grow_rotate taking advantage of vec doubling to avoid copying contents twice? 
2. dense lookup tree - based on rank or based on 'next_from' every Nth slot? 
    i think it needs to be dense, idk how we'd tolerate None's in the lookup tree.
    so it cant just be a BFO - B+ Tree style copy of every Nth element, so we cant reuse the mask. 
    when we grow_rotate if its address based itd lose half its info
    but doing it by rank means twice the upkeep right? 
    insert requires a bsearch normally, or it just goes at the end. 
    no that just becomes an s+ tree
    maybe tolerating none's in the tree is right? 
    grow_rotate can spread the tree out instead of deleting half its elements. 
    it just grows the same way the underlying data does?
    grow rotate can place elements from 8th slots onto 16ths, so its not just a spread but also an insert. 
    effectively a rebuild tbh. 
    i guess we just have to treat the 'none's as 'IDK'.
    so if we start at our root and the 5th child is the last < K, but 6th and 7th are none, in the next tier we start at 5th and keep reading right
        until we find an item > K in that tier. 
    if we hit the end of a tier or find an item > K we descend to the prior items child. 
    would be nice if mask supported a fast 'nth' to skip count by DEGREE. 
    i think in terms of growth logic, when the topmost tier exceeds DEGREE*DEGREE in length, we create a new tier at the front. 
    so items 0..DEGREE represent the new 'root'. They hold just the handle - the heap isnt copied. 
    DEGREE+1..DEGREE*DEGREE+1 hold the next tier of the tree.
    its probably wise to keep a second mask for them? 
    wonder how much overhead itd be to just store a `Vec<Vec<Handle>>`. 
    I think regarding growth, each time the bottom tier runs out of space we need to realloc.
    each tier has enough empty room at the end of it before the next starts to fully address the bottom tier once it fills its capacity, and once it does each doubles. 
    so if the leaf layer appends a 257th item at degree 16, the root goes from 16 wide to 32 wide, the leaf layer goes from 256 wide to 512 wide, so overall we go from 268 to 544. 
    So then, tree block is distinguished by the prefix of a BFO B+Tree/skip-list like structure. Every nth slot of the leaves is represented in the next higher tier of the tree.
    I think skip list may be more accurate as the tree doesnt necessarily have a root right?   

# Bimap

Map<K,A> and Map<V,A> where each points at the other
Vec<(K,V)> + Set<A> + Set<A> where set 1 stores ptrs to vec in K order and set 2 stores pointers to the primary ordered by V
    maintains insertion order!
Map<K,V> + Set<A> where set 2 stores pointers to set 1 in V order. 

did 1, perf is comparable to btreemapx2, memory is generally better while lookup/insert are often worse. 

# Fetch Quantity Is proportional to distance, now for reverse
ok the 'fetch 1 extra per budget length searched' 

[1,2,3,4,5] -> [5,4,3,2,1] without issuing any deltas. 
the translator needs to know things are reversed and it has to get a new offset. 
subsequent pushes will make it 
[5,4,3,2,1,0,255,254,253]
our formula went from 

p2a(x) = ( x + offset ) rol 1 
to
p2a(x) = ( offset - x ) rol 1 
where offset went from 1 to 5. 

the treeblock's translator uses a function pointer specialization trick to optimize away the cost of unused parameters - we can do the same thing here to avoid incurring an extra instruction on each translation negating x or not.
translator of course stores the bool 'reversed' but it doesnt use it in translation, only when choosing a specialized function.

make a new rust module for the translator and implement this.
the reversed field goes from block to translator, the block can just use translator.reversed() to query it and translator.reverse() to toggle it. 

meanwhile block.place keeps a running sum of all the slot positions we insert at. 
when we grow and rotate, it doubles. 
when we reverse, it reflects around len. 
if it falls below 1/4 len once len > budget, we reverse. 
# Adaptive block there, transitions now

All the data is shared but behavior branches on bias - maybe i can call it mode? 
The AI is biased towards a single implementation, likely because of the modifications we'd have to make to the tests.
I'll move those to another module and link them like the other files in the crate, and comment them out until theyre needed.

Right now 'open' is way overloaded - its doing several jobs at once
    - find a slot using the mask
    - open a slot at the back if its near that
    - make space if none can be found via rotation
its also infallible.

The flow should be 
insert
    - basic checks
    - try insert 
    - if successful return, otherwise...
    - look at heuristics to determine which adaptation is appropriate,
    - apply it and try again

meanwhile the arena wont use pub insert, itll use try_insert.
try insert should guarantee no mutation on failure. 

also is the unsafe in try_alloc necessary? Id think slice.copy_overlapping would be fine, if theres some efficiency gain to be had tho idc.

grow_rotate should return an error not a bool, clearer. also the comment should explicitly state that it errors when there isnt enough address space to create
an equal number of free slots next to filled ones. 

i think push back would be simpler if the hole check was just spot & (bit_width-1)

regarding the actual single block allocation strategy : 

sequential mode : 
random insert pattern : none found within budget, new item position isnt withing budget/2 of an end
reverse insert pattern : none found within budget, spot isnt within first budget/2 elements.

or maybe budget when len > budget * 2 , otherwise budget / 2 
maybe we want biases to develop aggressively early on and become harder to change as the block grows.

so the dials we can read
insert position
block fill

the levers we can pull
switch mode
balance - distribute items evenly over occupancy*2 slots

mode features?
random : 
    grow and rotate at 80% fill
sequential 
    insert a blank item every BUDGET'th append
reversed 
    position and iter behave differently

since we cant split theres no point in trying to handle middle sequential inserts, theres nothing to be done... or is there? 
what if we move free space there? 

# BlockBlock
actually, another idea.
i previously thought to make an arena of 256 item blocks, where each block had its own bias, and items could be bumped from one to another, or they could split etc.
The arena could form a tree of blocks for fastish lookup. 

What if i do that but over regions of a 'superblock'. 
blockblock stores an array of 'biases', one per 256 element region.
ok this is basically becoming the arena though so idk the benefit over just ... having them be separate allocations. 
lets defer this

## Ok then simple-ish adaptation

follow the insert flow from earlier, here's our heuristics for when try_insert fails

1. is the position of the item near either end?
2. is the block's occupancy high or low for the current strategy? 

since adaptation only occurs when try_alloc doesnt find a space within budget - including one AT len (grow back effectively)
it cant occur until we have at least budget items, and we cant go sequential->random until we have at least 2*budget items. 

actually maybe this is a good example of a 'sliding scale' we can use instead of a hard bias - a none-stride
start high, on middle inserts it dips down from BUDGET(8) to 4 to 2 to 1. 

we could measure the distances from the prior insertion points as data collection instead of just 'near end or near start'.
or we could measure the actual consumption of the slots we're leaving. 

## Batched insert? 

keep a WAL of say, BUDGET elements - a queue that we insert them into before dumping them into the block when the queue fills up. 
Any query checks the WAL before hitting the block. When the WAL fills up we sort it and batch insert.
We can do heuristics on the data as its batch inserted. 

check - 
is the WAL presorted?
is it reverse sorted?

if we batch binary search where each item would go in the block, how many unique locations do we get? 
how many items are stacked on a single location? 

Reverse and None Stride basically comprise our strategy. We also know our occupancy (total slots, occupied slots).

None stride should increase when we're inserting in the middle as often as we're making space there.
failing to find space in the middle might mean we should decrease it (more open slots from appending) or grow_rotate. 

I guess reverse is favorable when on average we're inserting more at the front of the array than at the back. 
if place keeps a running total of (spot) we've inserted, we can easily amortize the cost of computing the mean insert position of an item in the block. 
If its significantly biased towards the front, we should reverse it.

We can also look at the average distance we have to look for a found slot - the average length of a slide we're performing. 
greater than 1 i think is a red flag. 
if appends are effectively 0 , and say we're inserting once every BUDGET=none-stride in the middle, then we get an average of 1. 
Thats ideal then, but higher means we're mostly doing middle inserts and looking too far for an open slot. 

Even if the items are say, distributed in 4 clusters within the block, the WAL hack wouldnt catch that but this method would.

the WAL hack WOULD tell us exactly where to put free space though, or where to split. 

## Balance

basically, take each item and place it at rank*2. deltas is gonna swell up but so be it. maybe the price of using a single block is that it cant handle clusters within itself well, vs an arena. 

## Data gathering

mean slide and mean position do tell us how well our current strategy is performing. 
the WAL's contents tell us if the data is reversed and or sequential, and could facilitate faster insertion.
since we have to treat the block as a single cluster (we cant split or bump), we cant do much for middle insertions besides balance or grow and rotate. 
so how do we decide which? 
balance when occupancy isnt high enough to warrant a grow and we cant find space locally.
perhaps we could balance-region? repeatedly grow and rotate'ing due to a middle dense region should leave its surroundings barren right?
The overall block would be less dense than it should be? 

## Dense regions

a strict series of ascending/descending inserts in the middle of the block, causing it to grow and rotate repeatedly , will leave a occupied pattern similar to a gaussian.
The middle BUDGET will be dense, then the next budget/2 live items on either side will be 50% occupancy, then the next budget/2 live items will take 2*budget slots on each side, and so on. 
thats IF we grew and rotated each time we ran out of space in the middle. 

instead if we say, get the nearest budget open slots and move them adjacent to the insert position preemptively, we end up with a doughnut. 
Then, next time we'll see an even bigger dense region - at least 2*budget right? 
so we repeat, relocate items to make space for a 2*budget hollow. 


## IF we handle dense regions like that...
grow and rotate could be reserved for genuinely a high occupancy state in the block when we fail to find a slot. 

idk if we still need modes tbh
knowing if the block is reversed is of course helpful

but if we're willing to just make a hole proportional in size to the dense region around our desired spot, 
the question becomes - how big before we'd rather just spread the contents of the block? 

maybe once the dense region accounts for say, half the elements in the block? 
Also maybe we shouldn't leave the dense region around the hole *completely* dense. only half is due to the local sequence if its ascending/descending, the other half would be nice to keep sortof sparse 
if possible.

i think we fix none stride at budget, use that for push_back and for hollow_region's dense parts. 
but that makes finding the size of the dense region harder. 
also any growing and rotating will break up all the dense regions too. 
maybe thats desireable though. 

we would be able to tell if a insert isnt at the center of a dense region. 
maybe in that case we can spread out a part of the region. 

Delta definitely needs a variant for `Vec<NoneSlide>`. 
NoneSlide can take an additional field for how many nones are sliding - 2 adjacent at the same time is half the cost of sliding 1 none twice. 

## Modes/biases mostly fall out

we already insert at the end via push back, 
find space within budget of the end via grow_back,
make space when we cant find any at low occupancy via make_hole or balance
make space when we are at high occupancy via grow_rotate
reverse when the average insert position is say, < len/4 

so how do we decide between making a hole, balancing a region, balancing the whole block, and grow-rotate? 

maybe like this : 
none-stride = 8, so we expect an occupancy of 7/8 for an ideal workload.
if it exceeds say , 15/16, we're hitting random or off-bias insertions. 
set budget to 16. 

if our insertion pattern is random, 1/2 is a good minimum, 3/4 is getting a bit high, 7/8 is definitely time to grow-rotate.
only bother though if we expect the space to be used. i guess the only case that doesnt is sequential appends to the end. 
So if we're not within budget of the end, we consider approaches other than 'append a none and slide it.'

so IF try_insert or try_alloc or find_slot or wahtever fails, we're not at an end.

the lower occupancy is, the more likely it is that we're just in a dense patch. 
if we're close to the center of it, we should make space here, otherwise, we need space all around. 
the bigger the dense patch is, the more likely it is that we should do something that affects the whole block. 

## Fetch distance as the heuristic

maybe we dont budget our search, but the further we have to go the more none's we bring. 
i think thats a simpler approach by far. 
track average position to know when we should reverse still.
if we're expecting to find 1 none per budget, then we should grow when occupancy is > 7/8 and our insert wasnt within budget of the end. 

lets set budget at twice none stride.
if we cant find a slot within budget, we're definitely in a dense region. 

so say we find the closest slot - its 9 spaces away. we have to keep looking until we find another within the next 8, and if we dont then we're looking for 2 more. 
as for the accumulating slides - once we get the last one, we slide it to the 2nd to last, then slide those 2 together to the 3rd to last, then those 3, etc. 

if find slot becomes 1 directional - only looking to the 'right' then we can tell if the sequence is ascending or descending based on the slots position relative to the dense region. 
is that useful now though? 
it makes computing iter from the none slide easier. The last one is a 1 none hop, the second to last is a 2 hop, etc. 






so whats the threshold? 


# Picking back up

from last time : 
```
so the tools i need for all this are
bias - high and low threshold 
back - ptr to last to calc density from
asymmetric find_slot
rotate - make space between elements by moving them such that they wind up at their rotated address
balance - move items to pos = a2p(p2a(rank))
pack - move items to pos=rank 
derotate = reduce rotation - should pack elements if theyre balanced prior. 
```

so lets think about what SBlock struct needs.

```rust
    struct SortBlock <K,A> { 
        translator: Translator<A>,
        data : Vec<MaybeUninit<K>>, //len useless
        mask : BitVec,
        bias : InsertBias,
        len : A,
        back : A
    }

    enum InsertBias { Append, Prepend, Insert }
    struct Translator <A> { rotation : u8, offset : A }


```



# SortedBlock Interfaces

### SortedBlockSet<K,A>
--pub interface--
insert(&mut self, K, &mut deltas : Vec<(usize,usize)>) -> Result<A,K> //deltas maybe custom type? 
remove(&mut self, K) -> Option<K>
find(&self, &K) -> Option<A>
occ(&self) -> usize
cap(&self) -> usize
iter(&self) -> doubleended exact size iter
range(&self, &K1, &K2) -> RangeIter
new() -> Self
from_vec(v : Vec<K>)

--convenience-- 
contains(&self, &K) -> bool 
max_capacity() -> usize
is_full(&self) -> bool
high_occupancy(&self) -> bool
min(&self) -> &K
max(&self) -> &K
nth(&self, n: usize) -> &K

--sealed interface (for arena) --
split(Pos)
split_range
set_bias
try_insert(&mut self, K, budget : usize, &mut deltas) -> Result<A,K> 
bias(&self) -> BlockBias
reverse(&mut self)
reversed(&self) -> bool

-- pub getters --
get(&self, &A) -> &K //panics if mask says uninit
try_get(&self, &A) -> Option<&K>
get_unsafe(&self, &A) -> &K //no check
index(&self, Pos) -> &K //panic if mask is 0
try_index(&self, Pos) -> Option<&K>
index_unsafe(&self, Pos) -> &K
get_mut(&self, &A) -> &K //panics if mask says uninit
try_get_mut(&self, &A) -> Option<&K>
get_unsafe_mut(&self, &A) -> &K //no check
index_mut(&self, Pos) -> &K //panic if mask is 0
try_index_mut(&self, Pos) -> Option<&K>
index_unsafe_mut(&self, Pos) -> &K

-- internal -- 
closest_slot(&self, pos, budget) -> Result<Pos>
alloc(Pos, Rel, &mut Delta) -> OpenPos (holds mutable borrow of self)
try_alloc(Pos, Rel, budget, &mut Delta) -> Result<OpenPos>
place(&mut self, K , OpenPos) -> place an item into an open slot
remove(&mut self, Pos) -> OpenPos
move_open(&mut self, Pos, OpenPos, &mut delta)
grow_back(&mut self) -> increase cap to next power of 2
grow_rotate(&mut self) -> increase cap to next power of 2, move items from addr to addr rl 1
grow_reverse(&mut self) -> increase cap, reverse contents of block, reverse translator
prepend(&mut self, K, &mut Delta) - push front and slide items to nearest none
binary_search(&self, &K) -> Pos - 
balance(&mut self, deltas)

-- stretch -- 

insert_many( keys : &[K], deltas : &mut Vec<(usize,usize)> )
unsafe insert_sorted( keys : &[K], deltas : &mut Vec<(usize,usize)> )
closest_slots(pos, n, budget, &mut Vec<Pos>) //stretch
move_openings( openings : Vec<(src,dst)> , delta: &mut Vec<(Pos,Pos)>) //stretch 

## refining
i think the compromise im trying to brook between the try/force insertion variants boils down to use in an arena vs as a standalone datastructure.

arena allows
- bumping
- splitting
- everything standalone does

standalone 
- auto grow
- automatically bias towards insertion pattern via near edge insert detection

so insert must use try_insert , and if that fails at budget, adapt or grow depending on occupancy.
flow map 

insert flowchart : 
occupancy high : grow with current method via bias
    different biases can have different thresholds, middle ~75%, fwd and rev ~ 95%
try insert -> Ok(P) -> Return A
fail -> occupancy > 50% -> 
    insert near front -> grow_reverse
    insert near back -> grow_back
    insert in middle -> grow_rotate
fail -> occupancy < 50% ->
    near front -> balance & reverse
    near back -> balance
    in middle -> balance & rotate without growing

so how do i help with the bump / split detection
the arena doesnt use the insert flowchart
oh , try insert needs to return the position of the item it would go at even when it fails.
when try insert fails at low occupancy instead of balancing it will split range. 
if the block is at max_cap with high occupancy and we fail itll split at a position determined by the bias.
if its at max cap with low occupancy itll balance it. 

## arena insert flowchart
occupancy high (~75%) -> grow with current method via bias
    different biases can have different thresholds, middle ~3/4, fwd and rev ~ 15/16
try_insert-> 
    Ok(P) -> return A
    Err(P,K) -> 
        occupancy > 50% 
            insert at front
                split off front dense region
            insert near front 
                grow_reverse
        occupancy < 50%


i think i need a low and a high threshold for each bias 
middle: 50%,75%
back & front : 15/16, 31/32

append and prepend can manually leave 1 spot open every budget*2. when those get taken up its a sign of off-strategy insertions.
for middle, an abnormally low occupancy is the flag for off-strategy. we're making space that isnt getting used. 

lets make a matrix of red flags, cases when try_insert has failed. 

bias        pattern
append      append              occupancy/len == 15/16, insert near back not possible,          try bumping 
append      prepend             occupancy/len > 15/16 , insert is within budget of front,       split off
append      random              occupancy/len > 15/16 , insert is not near an edge              split range
append      middle sequential   occupancy/len > 15/16 , insert not near an edge                 split range
prepend     same as append but reversed 
middle      random              occupancy/len > .5      dense region in moderately dense block  split range
middle      sequential          occupancy/len < .5      dense region in sparse block,           split range, bias 

yk what, i can alter find slot so it looks further in the direction relative to an element that we're looking...
but thatd depend on binary_search's behavior , since that finds the anchor.
no actually wait
if i always favor the 'higher' side, repeated prepends to a sequence will run out of budget in a smaller dense region,
repeated appends will run out of budget in a larger dense region. 

that gets me a hint as to what the split off block's bias should be, and whether we're on strategy or not. 
dense region diameter
lesser if sequential / off strategy
greater if sequential / on strategy
much greater if random either on or off strategy. 

have to think about blocks that went from random->sequential also, theyll have terrible utilization, maybe should balance then reverse rotate to compact. 

## Improving Standalone flowchart with ideas
insert branches on bias
sequential biases check hot end first, then bsearch from there backwards
random bias bsearches starting from middle. 

so the tools i need for all this are
bias - high and low threshold 
back - ptr to last to calc density from
asymmetric find_slot
rotate - make space between elements by moving them such that they wind up at their rotated address
balance - move items to pos = a2p(p2a(rank))
pack - move items to pos=rank 
derotate = reduce rotation - should pack elements if theyre balanced prior. 




### OccMask



# Putting TreeBlock aside for a bit

An ordered map over ord components.
A sorted vec is dense, difficult to 'grow'. 
If its sparse instead we grow while shifting elements left and right.
The 'insert' caller needs to provide a `&mut Vec< (prev,new) >` for us to report changes - the number of things that were shifted. 
insert returns an address for the inserted thing.

Simplest form - a set
``` rust
insert (key, &mut delta) -> addr
remove (key) -> Option<key>
iter -> impl Iter<item=&key>
get(addr) -> &key
```

## Adaptive translator mode
Instead of using high bits first, we use low and offset/rotate as necessary. 

5,11,14,8,6,2,9,15,1

empty 
Translator ( offset = 0, rotation = 0 )
5 -> 0, alloc cap 2, address width = log2(2) = 1
5,x
11 -> 1, 
5,11

end insert
14 -> 2, realloc cap 4, insert at end so no translator mutation necessary, address width = log2(4) = 2
Translator( offset = 0 , rotation = 0 )
5,11,14,x
8 -> 1, deltas=[(2,3),(1,2)] 
5,8,11,14

mid insert
realloc cap 8, rotate addrs L1 before insert in 3 bit space, 6 goes at pos1 which after R1 is now 4.
Translator ( offset = 0, rot = 1 ) p2v = rot_r(1), v2p = rot_l(1)
6 -> 1,                         5,6,8,x,11,x,14,x
2 -> 0, deltas=[(0,4),(4,1)]    2,5,6,8,11,x,14,x
9 -> 5p=3a, deltas=...          2,5,6,8,9,11,14,x
15 -> 8                         2,5,6,8,9,11,14,15

front insert
1->15 in 4 bit space
offset += 8 so new post rot addrs 8..15 -> pos 0..8. 
this has to occur in a rotated regime though so rotation is applied first? 
x,x,x,x,x,x,x,1,2,5,6,8,9,11,14,15
....

deltas may need to be sorted? Or ordered so the 'into none' tuple is first.
i think the idea here is as follows : 

imagine we have 4 bits of addressed space, and we're growing up to 5 bits
if we're prepending, we've used up the space in 0b0000..0b1111, but we want all our previous things to end up at a higher address
so we want to use that space again, and the new stuff goes to 0b10000..0b11111. so we offset by 0b10000. 
if we're inserting within we want 0b0000x .. 0b1111x , so we just rotate the old addrs left. 
if we're appending we want 0b10000..0b11111 free, which they already are, so we do nothing. 

the question is how does that all work when we interleave rotates with offsets. 
how do we calculate offset for a new space in the first place? 
if our cap is 16 and we're going up to 32, thats 4 bits to 5 bits
so our offset if we're prepending is 1<<4? 

doesnt growing out bit width actually change all the addresses we've already given out in a way? 
say we gave out 8 , then we grow to cap 32 from cap 16.
say we'd only ever rotated via middle inserts, so r3
8 rl 3 = 4, so the phys was 4 but now its 2 in width 5. 
0b1000 rl 3 = 0b0100 = 4 , 0b1000 rr 3 = 1, and p2v=rot_r(rot), v2p=rot_l(rot)
so whenever we grow, if we've rotated we need to increase rotation? 

im worried that this grows into a string of translator mutations that cant be simplified...
if we're always rotating in space then thats always interleaving the upper half (new, empty) with the lower half, making space in between. 
if we had an offset already... is it wiped out? can it be preserved into a single op? 

say weve got 
2,3,0,1 
offset 
we want to grow via rotation
2,3,0,1,x,x,x,x -> 2,x,3,x,0,x,1,x ? is that right
if our formula was p + 2 % 4
its now (p + 2) rl 1 % 8 but that doesnt work
2 should be at 0 and now its at 4. 
whatd be correct is (p+2) rl 1 % 4 rl 1 % 8 
0+2 rl 1 = 4 % 4 = 0 rl 1 = 0 % 8 = 0 .
can it be simplified? 
0 + 4 rl 1 % 8 = 0. 
so if we rotate the offset it works? 
lets try the other numbers

before : 
3 rl<3> 1 = 6, % 4 = 2
3 + 4 % 8 = 7, rotation irrelevant. 

what if instead we start at bit_width=full, use shift instead of rotate, at each grow shift decreases and 
if its a prepend offset increases? 

init for u8 : translator = shift=7 offset=0
a2p = a>>shift + off , p2a = `a+off<<shift` 
so 
0,1,2,3 , shift=6 off=0 => 0, 64, 128, 196 
if we want to free it up to 
x,x,x,x,0,64,128,196
wed need offset=4, shift=5 right ? 
no thats no dice it gets us 128,160,192,224,0,32,64,96
it has to be a rotation, to get us 
32,96,160,224,0,64,128,196

so its what, offset 1 rotation 5 ? 
not quite...
the rotation has to happen last i think since 224..0 is only 32 while the rest is 64
p2a = ((p + 4) % 8 ) rl 5
a2p = p rr 5 % 8 - 4 
32 rr 5 => 1 % 8 => 1 - 4 => 252

addresses
0,64,128,192
scale down (>> 5)
0,1,2,3
offset  128 % 256
128,196,0,64
rotate left 1 (in 8 bit)
0, 128, 1, 129
rotate right 5
0, 1, 2, 3
rotate left 7? 
0,32,64,96

0,64,128,192,256,320,384,428
0,1,2,3,4,5,6,7                 >> 6
4,5,6,7,0,1,2,3                 +4 % 8
256,320,384,428,0,64,128,192    << 6

that reaches outside our addressable space though so instead maybe we can use rot
instead of shift 

0,64,128,192,x,x,x,x
0,1,2,3,4,5,6,7             rr 6
4 rl 6 = 1, 5 => 65, 6 => 129...
technically, that works. 
actually i think im worrying about this too much, logical space will open up bewtween 
the new addresses when we rotate anyway. 

p+4 rl 6 
1,65,129,193,0,64,128,192

a rr 6 - 4
0,1,2,3,252!
we need a mod, cant leave it up to the bw

p2a 
p = a rr 6 - 4 % 8 
0,1,2,3,4,5,6,7

a2p : 
a = (p + 4) % 8 rl 6 
1, 65, 129, 193, 0, 64, 128, 192

so our params are cap, offset, rotation
we cant just do wrapping add for the wrap.

so lets try some stuff out - 
initial conditions : 
rot = 7, offset = 0, cap = 2
[0,1] => [0,128]

appending 
[0,128,x,x] => [0,128,1,129] - this is equivalent to [0,1,2,3] rr 1 or rl 7 
so we mutate neither offset nor rotation, cap does increase to 4 tho, not that it matters. 

prepending 
[0,128] => [1,129,0,128] p2a = (p+2)%4 rr 1 or rl 7

inserting 
[0,128] => [0,x,128,x] p2a = p rr 6 or rl 2. 

OK so that works. 

can we prepend again? 
[1,129,0,128] off = 2 rot = 7 cap =4  => off,rot=?? [x,x,x,x,1,129,0,128]

off = 6, cap = 8 , rot stays 7 left or 1 right
like taking [2,3,0,1] and making [4,5,6,7,2,3,0,1] 
maybe instead we can do [6,7,4,5,2,3,0,1]? 
nah no way.
2 ideas
1. ring buffer
    - [2,3,0,1] => [0,1,x,x,x,x,2,3] - how even 
2. just rev the existing elements when we move them to the end of the new space. 
    - ie [2,3,0,1] => [7,6,5,4,3,2,1,0] - this is a repoint, otherwise we're out of order
compromise : repoint or move, cant do neither. 

well, i guess we can always do 
[0,128] == grow => [127,255,0,128] => [254,255,0,1]
thats the classic form anyway.
skip the % cap , wrap in full width address space. 

So prepending is possible , we dont need the % cap, we wrap in address space. 
however, it still makes prepending slower than appending. If we want it to be really balanced we should reverse the semantic ordering and treat it as 'on strategy' vs 'off strategy' push. 

the translator or the block can store a 'reversed' flag.
then prepending is functionally the same as appending, its just the semantic meaning of the ordering that changes.

the translator doesnt even need to know about rev i guess, thats a block concern.

we keep the blocks very small , u8 addresses, then aggressively bias towards an insertion pattern early on. That means when we're not reversed and we hit a prepend-grow, we reverse the order of the items and push the new one on the end after the realloc. 

## Block Bias
goal : prevent spurious array reversal
maybe a block can have 3 bias states - rev, middle, fwd 
they start by default rev=false , bias=none.
when we prepend at a grow point , bias moves towards rev. 
if rev=false and bias != fwd, we reverse the contents of the block and repoint via the returned delta array. 
etc. 

## Other notes
- a block that stores heapful keys/values can have a side buffer that stores the keys and values inline. 
- im thinking with the new translator scheme a tree of blocks becomes less... up for interpretation. 
- a single u256 mask can store occupancy, save us 224 bytes of space per block. 
- deltas have to be returned in an order such that a referrer can just loop over them and do 'swap(from,to)'. 

## Block Decapitation
say we start inserting a series of decreasing values in the middle of another block. it wont trigger a strategy change like that. 
in that case, maybe we should count where the none had to come from instead. 
within budget of an end = make it at the end, move items, bump after
otherwise, spread or split, depending on occupancy. 

maybe in the case where we fetch a none from the end, instead, we do so by bumping an item off the block to a neighboring one... if possible. 
i guess thats an arena level strategy? 

then we split out a section from a block if there isnt any space within bit_width of the desired location. cut out bit_width-1 items centered around the current and make 3 blocks from it. 

the caller can maybe infer when a bump is a good idea from deltas + the translator
if deltas includes an end element moving into a new space for example. instead of fixing it up we can pop it out and move it. leaves it up to the caller without changing the signature...

also implies insert into a block can fail, maybe if we have try_insert(...,budget) and insert() where insert forces it no matter how many items we have to move, unless we're at capacity. 

## Insert bulk
possibly faster? If we can sort the next n things we're putting into the block and find cases where theyll end up adjacent, we can do less shuffling around of items. 


## Database use
with a reverse map, as a column index, wed basically have
``` rust
IdxCol {
    revmap : Vec<Addr> // row/insert ord -> rank
    map : SortedBlock<Key, Row>,
    delta : Vec<(Addr,Addr,&Row)>
}

SortedBlock<K,V> {
    reversed : bool,
    bias : Enum{ rev, mid, fwd }
    block : Vec<MaybeUninit<(K,V)>>,
    occupancy : usize,
    mask : BitVec
    translator: Translator<u8>
}

IdxCol.insert(Key) {
    let new_row = self.revmap.len();
    let new_addr = self.map.insert(key,new_row,&mut self.delta)
    for old,new,row in delta {
        self.revmap[row] = new
    }
    self.delta.clear()
}
```

cool.

## Trait / Abstraction Ladder

I dont think store is necessary. 
If i do a bitvec/bitmap instead of the options i think i can make find_slot faster. 


# Node Impl Flexibility changes
I felt like the current traits assume children are stored in a vec indexed 0..len where len < DEGREE and > 0. 
I planned changes to support greater flexibility in how nodes store/index their children with ai, this is its preliminary summary.

    Node
    - const PACKED: bool — do inserts/removes shift subsequent ChildPos? Gates the hop: hop iff CHILDREN_PACKED && pos < gap(). Slotted nodes never hop.
    - fn gap(&self) -> ChildPos — node-reported; crate rule stays fixed: parent after children with ChildPos < gap. Packed reports a count/degree-derived value; slotted reports ChildPos(DEGREE/2) constant.
    - Doc re-scope: DEGREE ≥ 3 gates split consumers only — DEGREE=2 rotation consumers are legitimate (they skip SplittableNode entirely).

    NodeCursor
    - children() -> impl DoubleEndedIterator + ExactSizeIterator<Item = (ChildPos, B::A)> — no default impl, yields in ChildPos order.
    - lookup(&self, k) -> Self::Lookup — type Lookup: Lookup<Self::A>; consumer-implemented, (ChildPos, Ordering, K) demoted to its private representation (K by value, K: Copy). The crate never interprets Ordering; it asks two questions:

    trait Lookup<A> {
        fn insert(&self) -> (ChildPos, Rel);    // anchor for suggest_insertion
        fn descend(&self) -> Option<ChildPos>;  // routing/equal-policy — search's only need
    }

    NodeWalkerMut
    - insert_child(k, payload, addr) -> ChildPos — child_idx arg dropped; placement is node policy (required for slotted nodes — the crate can't compute their slots). remove_child(child_idx) keeps its arg: removal targets, insertion places.

    SplittableNode
    - split(&mut self, split_at: ChildPos) — takes the split point; midpoint no longer hardcoded.
    - new_root(r_a) → new_parent(r_a) — same construction serves root promotion, insert_parent, and burst's inode.

    TreeWalk (consuming the above)
    - suggest_split(s), suggest_split_relocate(s), suggest_insert_parent(), suggest_hop(shift) -> Option — per the corrected table.
    - Suggestion bodies become small enumerations over children() (.filter(slot ≥ s).nth(h−1)) instead of index arithmetic — arithmetic that's meaningless for gapped slots.
    - suggest_insertion consumes Lookup::insert().

    Division of labor after all of it: crate keeps the ordering rules (layout = ChildPos order, gap comparison, hop choreography, suggestions); node owns placement, routing, slot semantics, and storage. The crate's only operations on a ChildPos are compare, enumerate, and hand back.

review of that : 
children_packed - insufficient, just because its not packed doesnt mean the mid-rank child or mid-address child didnt change on insert. 
gap - name is ambiguous, midpoint would be better. still insufficient though. 
note - K must be copy?

    the bits on gap and children packed - i dont think itll work. i think nodewalker needs a middle_child() -> ChildPos , and child(childpos) needs to return an option. when nw.child(nw.middle_child()) changes after an insert, we hop.

some discussion later settled on this shape

```rust
    // NodeWalkerMut:
    /// the child that would slide across the midpoint if we insert at `lookup`'s
    /// target, if any. None = no hop. internal movement is irrelevant — only a
    /// midpoint crossing concerns the layout.
    fn insert_would_cross_midpoint(&self, lookup: &Self::Lookup) -> Option<ChildPos> {
        if !B::N::CHILDREN_PACKED {
            todo!("{} must impl insert_would_cross_midpoint for non-packed storage", ...);
        }
        let (pos, _) = lookup.insert();
        (pos.0 < B::N::DEGREE / 2 && self.child_count() >= B::N::DEGREE / 2)
            .then_some(ChildPos(B::N::DEGREE / 2 - 1))
    }

    /// mirror for removal: the child that would slide back across the midpoint.
    fn remove_would_cross_midpoint(&self, at: ChildPos) -> Option<ChildPos> {
        if !B::N::CHILDREN_PACKED { todo!("..."); }
        (at.0 < B::N::DEGREE / 2 && self.child_count() > B::N::DEGREE / 2)
            .then_some(ChildPos(B::N::DEGREE / 2))
    }
```

## In Order Meaning - Child Ordering Semantics
Ok after some deliberation:  
in order is relative to child pos. 
in order works under the assumption that the children are sorted by key.
sparse is allowed, its not rank order, its child pos order. 

binary trees wouldnt work under packed + sorted, 
btrees may want to take advantage of sparse nodes but still have to reckon with their assignment influencing traversal order. 

     ❯ one hiccup i notice - its not a dealbreaker for anything, but 'layout order' isnt necessarily 'value order'. right? a node with multiple 'values' per inode like a btree shows up multiple times in the value enumeration, while a tree with some nodes that dont store values like a b+ tree has some nodes that dont show up at all in the value enumeration. not super sure how to feel about that or if its relevant...
     ---
     The real consequence is for the planned ordered-iteration surface (the IntoIterator future work): it's clean for B+ (value order = leaf-chain order, inodes invisible to the iterator) and for 1:1 shapes, but a regular B-tree needs a value cursor that interleaves the parent's keys around its gap — "visit the parent" split into k visits between child halves — which the walker's node model can't express. That's the same territory as the deferred keys() iter hook, so it's a known-open spot rather than a new problem.

     How to feel about it: fine, as long as the docs never claim value order — only node order. Maybe worth one line in the ordering docs stating the multiplicity contract explicitly so a future regular-B-tree consumer isn't surprised.

i *would* like the type system to care though, if a walker's state goes stale.
namely if any mutation happens to the block while its alive, but not through itself.
its a bit paradoxical.
at the same time theres operations that need to be in multiple places within the block at the same time.
like we need a tree equivalent of 'split at mut', so that we know 2 subtrees arent overlapping.
maybe thats the right track.
find slot -> slide none -> apply slide -> insert  - all of these operate under an unspoken contract that the block won't be mutated in between them.
on one hand , that makes me a little more comfortable with the idea of walkers going stale.
on the other, i want to know how the system could be engineered to be more foolproof.

find slot finds a none slide
the set of things that 'owns' is all the referrers to the items in the none slide, the items there, and the none.
even more specifically, its the specific ptrs within the referrers, the nodes that are moving, the parent pointers of their children, and the none.

however since all those ptrs are singular, so long as no other none slide physically overlaps this one, the referrers dont overlap either. 
then walkers with indexes that cross the split mut point would oob index. 
the address / translator arithmetic gets gross too. 

it would be nice if it at least guaranteed the walker couldnt outlast the lifetime of a borrow used to create it. 
maybe the save/load thing was underrated.
it gates the ability to me, so consumers cant accidentally do it. 


another concern i had - the current nibble trie is sorta a hybrid btree/radix trie. most nodes are largely empty (degree 16, nibble=4bits so 4 possibilities ,
usually 2-3 occupied, more towards root less towards leaves) , so i created distinct leaf/inode types, the leaf types dont actually store values, they just inline
up to 16 nodes in an internal mini-tree. once those fill up they 'split up' where the root of the tree becomes a proper node with its direct children becoming
its contents, and the grandchildren all become roots of their own leaves.

the new children would all be sequential, the current node can become the parent. but the degree of the split is variable. id need find_n_slots. the interface
would be what ... split_n_off ? split_n_up? or do we just give the consumer N spaces + addresses to insert children into?

if the ordering is in order thered have to be a parent hop, which we dont give the consumer the tools to do. not like a radix trie should be in-order.
to know what slot the parent should go into wed have to know the child_ids of each child that'll be produced.

so something like 'split_n_off(children : &[childpos])'. that could force an allocation when we otherwise wouldnt need one.
im leaning towards doing the orderings separately lately, its getting complex unifying them all into a single impl.
I worry itll lead to mistakes.

maybe the single treewalkermut impl should be split up by ordering and consume treewalk.
itd be less complex to develop them one at a time then unify later.
what would we need from the consumer to even implement that ? 
a splitnode function that produces a vec of nodes? 

im wondering about all this 'rewiring on behalf of the consumer'. 
itd just be a matter of 'heres a slot' if it werent for the fact that the parent had to hop sometimes to maintain the ordering, 
or that the root may change and the block needs to know that. 
binary trees seem like theyre the only ones that benefit from in-order and they never split, so their children dont cross over the midpoint.

so new direction : 
in order intended for binary trees, impls rotation methods
preorder intended for b/b+trees, when N : split node, impls spiltnodewalker methods
postorder - unimpled. 

walkers dont permit hopping. 
walkers dont impl wiring, thats consumer side, we just supply open slots at the correct relative position.
open_after , open_before, open_before_after, open_n_after, open_n_before
or just 
    open_here(rel), open_n_here(rel)
and for convenience on preorder
    open_child(childpos, rel), open_parent(), open_parent_child(childpos, rel)
meanwhile inorder provides
    rotate_left, rotate_right, 

on the consumers side, if they want to split a node in preorder: 
    open_child(midpoint child, before/after), 
    then the consumer splits their node into that and repoints. 
if they want to split their root node,
    open_parent_child(split_at child, rel) -> 2 open slots. 

now the natural flow for the consumer is 
create walker
goto position to insert/split from
get open slots from walker (consuming it)
use them to insert nodes into the block. 

after some more discussion with glm : 
    set_root
    split_block(left_root : N, right_root :N ) -> (Self,Self,N); 


#  Vocabulary Updates
| old (below) | now |
|---|---|
| vaddr, virt, virtual, vptr, `P` (the generic) | address; trait `Addr` (ex-`BlockIndex`); generic param `A` |
| phys, physical, `p` | position; newtype `Pos(usize)` |
| child idx / gap index (bare usize) | newtype `ChildPos(usize)` |
| `v2p` / `p2v` / `vdist` | `a2p` / `p2a` / `adist` |
| `vget` / `first_vaddr` / `last_vaddr` / `root_vaddr` | `aget` / `first_addr` / `last_addr` / `root_addr` |
| `fix_p` / `affects_p` / `fix_v` / `affects_v` | `fix_pos` / `affects_pos` / `fix_addr` / `affects_addr` |
| `as_halfptr` / `from_halfptr` | `as_half` / `from_half` |
| `before: bool` / `after: bool` / `dir: bool` (side args) | `Rel { Before, After }` |
| `SignedBlockIndex`, `SignedNum` | removed — unused |

Semantics, so old entries still parse: `Pos` is the slot in the store's array
(the truth — pos 0 = min, pos len−1 = max); `Addr` (u16/u32) is the stable name
that survives relocation; `ChildPos` is a slot in the parent's child sequence, and
as an insertion gap it may equal `child_count`.


# Tree Operations
structural allocs/deallocs a tree may perform. per flavor, then by slot effect.
0-alloc rewiring ops included (rotate, borrow) - they reorder traversal, which is layout here.

Binary Tree
- Init Root - 1 slot at root pos
- Insert Child (new leaf) - relto parent, 1 slot at subtree boundary
- Rotate L/R - 0 alloc, rewires 3 edges
- Double Rotate (LR/RL) - 0 alloc
- Join / Split Tree - 0 alloc, wholesale regraft (treap/splay style)
- Remove Leaf - 1 dealloc
- Remove 1-child - splice child up, 1 dealloc
- Remove 2-child - successor swap then remove-leaf elsewhere, 1 dealloc

B / B+ Tree
Init Leaf Root - 1 slot at root pos
Split Leaf - 1 alloc, may be biased (edge insert)
Split Inode - 1 alloc, sep promoted (B) / copied (B+)
Split Root - 2 allocs, new root + sibling, height +1, old root may relocate
    splits cascade up
Redistribute (borrow) - 0 alloc, edge moves across siblings
Merge - 1 dealloc, sep absorbed (B) / dropped (B+)
    merges cascade up
Root Collapse - 1 dealloc, root pos moves, height -1
    (or dealloc empty root; consumers may keep a sentinel instead)
Remove Entry - 0 slots, underflow triggers borrow/merge/collapse

Trie
Init Root - 1 slot at root pos
Insert Child - relto parent, 1 slot
Insert Parent - subdivide edge above current, 1 slot, current re-parents
    (positioning is ordering-dependent)
Split Edge (burst) - 2 allocs, new parent + sibling ( allocates a new internal node above the leaf that discriminates on the next character, plus a new sibling leaf to take the entries on one side of the discriminant ) 
Splice (path compress) - 1 dealloc, inverse of insert parent, may cascade
Prune Leaf - 1 dealloc, may cascade splices
Graft/Prune Subtree - 0 in-block slots (cross-block = arena/forwarding)

By slot effect (the doa lens - slot count drives find_slot/find_2_slots,
root pos moves drive RootPos fixups, order changes drive slides)
1 slot at root pos       : init root
1 slot adjacent          : insert child, split node, insert parent
2 slots + root pos move  : split root, burst
1 dealloc                : remove, merge, splice
1 dealloc + root pos move: root collapse
0 slots, order changes   : rotate, borrow, regraft

Layout cost by ordering
preorder  : split/merge = adjacent slot, no slides; rotate/borrow = parent hop/subtree slide
inorder   : rotate/borrow = free (seq preserved); split/merge = parent hop
postorder : split/merge = adjacent before parent; rotate/borrow = parent hop/subtree slide

## Walker Interface to Support Tree Methods

Where does the cursor wind up? 
treewalkermut
insert_child -> winds up on child
rotate_l/r -> winds up on subtree root
splice_parent -> remove a node's parent, parent's children become its grandparents children. GrandParent must have space. 
remove_leaf -> remove a node with no children. 
insert_parent -> winds up on parent. 
yield_l/r -> doesnt move

splitwalker
split_child -> winds up on new child
split_root -> winds up on new root

## Suggestions
TreeWalk
existing stuff prev/next suggest_insert_child, suggest split 
in any case where we insert or move a node we need a suggestion - insert child is the easy one. 
split node, split root, insert parent, split parent edge (burst)

whenever we remove a child also the parent may have to hop.
// TreeWalk — per-ordering impls:
//cc = current child count, h = DEGREE/2, s = split_at (first-moved index; children 0..s−1 stay with X, s..end go to Y).
fn suggest_insertion(&self, child_idx: ChildPos) -> Suggested;               // unchanged
fn suggest_split(&self, split_at: ChildPos) -> Suggested;                    // + s arg
fn suggest_split_relocate(&self, split_at: ChildPos) -> Option<Suggested>;    // new
fn suggest_insert_parent(&self) -> Suggested;                                // new

┌───────────────────┬──────────────────┬───────────────────────────────────────────────────┬──────────────────────────────────────────┐
│        fn         │     preorder     │                      inorder                      │                postorder                 │
├───────────────────┼──────────────────┼───────────────────────────────────────────────────┼──────────────────────────────────────────┤
│ insert_parent     │ Parent{Before}   │ if cc > h: Child{cc−1, After} else: Parent{After} │ Parent{After}                            │
├───────────────────┼──────────────────┼───────────────────────────────────────────────────┼──────────────────────────────────────────┤
│ split(s)          │ Child{s, Before} │ Child{s + min(cc−s, h) − 1, After}                │ Child{s−1, After}                        │
├───────────────────┼──────────────────┼───────────────────────────────────────────────────┼──────────────────────────────────────────┤
│ split_relocate(s) │ None             │ if s < h: Some(Child{s, Before}) else: None       │ None — the split anchor does double duty │
└───────────────────┴──────────────────┴───────────────────────────────────────────────────┴──────────────────────────────────────────┘

- split_root = (suggest_insert_parent, suggest_split(s), suggest_split_relocate(s)) on the root; driver pairs into find_2/find_3 + RootPos handoff.
- burst = suggest_insert_parent() then suggest_insertion(1) on the new inode (stepwise-safe; precompute for open_two if wanted).
- yield/adopt = suggest_insertion(0 | cc) evaluated standing on the sibling.
- remove hop (opposite of insert child) (inorder, j < h) = Child{h, After} — driver-constructed or a direction param on hop_current.

# Reviewing again
im trying to get the code to a higher level of quality and robustness.
I think moving the responsibility of updating each abstraction level's data to that abstraction level is a good start.

Beyond that, i think having the walker move in predicable ways per operation is another goal - it provides a useful invariant to users of the walker, and ourselves. 
In general it should not change what node 'current' refers to when inserting. 
On split, we have a bit of a conundrum.
Lets think conceptually for a bit. 

Also having a dedicated before/after enum would be nice. 
I think save() or recording depth before descending to the proper position and returning 'before/after' would be better. 
Another invariant i guess i want the walker to work with is locality. 
Insert_Child should be before/after current position , and return child_idx of the new insert. 
Insert_parent should refer to the parent of the current node.
Since the block needs to be constructed with a root in it, we need init_root() -> Self on node right? 
Keeping in mind a btree's first root is a leaf node.
also is 'root_fix' a necessary fixable fn? 
In TreeWalk, preorder, split position is calculated from current child count, not from degree. Not sure thats right. 
Also treewalk's preorder impl, subtree first returns 0?? That seems like a giant bug. 

## Split semantics
i dont want all splits to be binary fissions.
midpoint() - return child_idx of the median node (DEGREE/2 generally but not necessarily). 
split_inode(idx) - idx..end children go to the right node, the rest stay left, new entry inserted in parent. 
split_subtree(idx) - idx gets promoted as sep for a new root node, who's children are the left and right halves of the current node.
rewiring handled by node walker with insert_child.
split_leaf(idx) - simpler than the others, common case. 
new_inode_root(k,payload,child,child) - used to construct a new root, needed on SplitNode. 

Since split_subtree allocates space for 2 new nodes, it needs a helper from suggested. 
split_root_suggestions -> (Suggestion, Suggestion)? 

## Psuedocode for revised fns
store layer
find_slot(anchor, before/after, budget) -> `Option<NoneSlide>`
slide_none(noneslide) -> OpenSlot, 
insert(openslot) -> P 

block layer : 
find_slot(anchor, before/after) ->  FoundSlot {noneslide, GrewFixup}, noneslide + GrewFixup 
slide_none(noneslide) -> OpenSlot, 
insert(openslot) -> P 

so the TreeWalk level wrapper is
`insert(&mut self, before/after, B::N) -> FoundSlot, P`

internally it fixes up the run, applies grew fixup and noneslide to itself, then returns the foundslot so the caller can fix up anything theyve got. 

insert_child becomes : 
    get suggested insertion spot, 
    goto it, 
    insert provided node at position, 
    get P, 
    ascend, 
    insert_child on the parent. 

for split we need a new helper - `save` -> WalkerState : Fixable
the set_position is replaced with `load(ws)`.

split child node becomes : 
    ensure parent has space, 
    save depth, 
    get suggested spot to split into, 
    goto it, 
    need a block primitive - split_from(&mut self, from : usize, before/after) -> (P, K, Payload), 
    insert into parent

split child node for in-order when split_idx is <= DEGREE/2 && cc >= DEGREE/2: 
    position walker on parent, 
    save depth. 
    walk to hop position, 
    save, 
    ascend back to parent, 
    walk to suggested split position, 
    find_2_slots( before/after, WalkerState, before/after) -> (OpenSlot, OpenSlot), 
    ascend to parent, 
    get position of split child, 
    split_from(child_position, open slot). 

split root: 
    suggest split position wont work as well i think, 
    since theres no parent. 
    TreeWalk needs a supporter here, suggest_split_root -> 2 suggestions, one for left child and one for right. 
        The 'leave old root at root with single child as old root' is wrong, the ordering is violated. We need find 2 slots. 
    save depth
    Walk to the left suggestion, 
    save, 
    ascend, 
    walk to the right suggestion, 
    find_2_slots()->(open,open), 
    use split_node::split_root(&mut self, P left, payload left, P right, payload right) -> (Self, Self). 

Also ive been getting the feeling that BlockIndex should be called address and use A instead of P. 

Anywho i think that'll be a less messy and safer way of doing things - have each layer worry about keeping its own data correct by wrapping the lower level functionality in an abstraction that automatically updates it, and have the walkers support save/load , while having the saved states be fixable. All out 'allocation' bits need to be done atomically, whether its fine 1 or find 2. Continuing this tomorrow. 

## Action items and principles
Node::init_root - needs impl
Node::new_root(children : &[(K,Payload,P)]) -> Self
//walker must not move - it must stay on the parent, not end on the new node.
TreeWalkHelper::get_open_slot( before/after ) -> FoundSlot
    let ns = self.find_slot( relative )//does grewfixup automatically
    return self.apply_slide( ns ) 

Block::find_slot, find_2_slots, slide_none, all automatically upkeep blockdata, blockdata : fixable

now, inorder does have to hop the parent. 
That requires a second open slot - something we cant get while the tree is in an unwalkable state. 
so we have to allocate 2 slots from the getgo - one at the hop position, one for the new child. 

We can use save/load to do that safely. 
Walker Save/Load -> State : Fixable

InOrder insert_child when child_idx <= DEGREE/2: 
    Save depth at parent
    Walk to hop_to position
    save state1
    ascend back up to parent depth
    walk to child insert position
    self.block.find_2_slots( b4/after, state1.position, b4/after) -> Found2Slots
    apply double slide -> open slot1 and 2
    state1 fixup
    swap_open parent to open slot 1 with helper that does swap fixup automatically
    insert node at slot 2
    wire to parent
--- 
Ok so theres some places there i see manual fixups of lower tier data, i dont wanna see any. 
    (outdated comment referring to prior version of psuedocode which no longer exists).
TreeWalkerHelper needs to wrap block functions and fixup itself internally

open_slot(before/after) -> FoundSlot //fixes self up
open_2_slots(&mut self, b4/after, state, b4/after) //also fixes self up
swap_open(&mut self, open_slot) -> SwapFix, OpenSlot

I think those examples show itd be nice to have one more save function for perf reasons : 
save_new()->savept
save_over(&mut savept)
load(savept)

//doesnt move cursor from current node
walker.apply_slide(&mut self,ns) -> OpenSlot
    if ns.from==ns.to { return };
    let istate = self.save_new();
    walk_to_slide(ns);//somehow we have to make sure we're at the 'to' side. 
    let (fwd,bak) = if ns.from > ns.to { (Self::next, Self::prev) } else { (Self::prev,Self::next)}
    let count = usize::AbsDiff(&ns.from,&ns.to);
    let delta = ns.delta;
    istate.slide_fix(ns);
    let mut open = Open(ns); //gets the open slot at ns.from, consumes ns    
    for _ in count {
        if !self.is_root() {
            let state = self.save();
            let pos = self.position();
            let (parent,child_idx) = self.parent();
            self.ascend()
            self.set_child(child_idx, pos + ns.delta);
            self.load(state); // child now points at wrong place, have to load.
        }
        if !self.is_leaf() && N::HAS_PARENT {
            let children : = self.children();
            for child in children {
                let state = self.save();
                self.descend(child);
                self.set_parent(state.position + ns.delta);
                self.load(state); //cant use ascend cuz the child now points somewhere else
            }
        }
        open = self.swap_open(open);
        fwd(self);
    }
    self.load(istate);
    return open
    
apply_double_slide(&mut self,ds) -> (OpenSlot,OpenSlot) {
    let savept = self.save()
    let open1=self.apply_slide(ns1);
    let open2=self.apply_slide(ns2);
    savept.fix_ns(ns1);
    savept.fix_ns(ns2);
    self.load(savept);
    return (open1,open2);
}

## Splitting 
the real test. 

split_root()
    walk, get the suggested positions for the new 2 children of the root
    save at the first, go to the next, self.open_2_slots()->Open1,Open2
    ascend to the root
    let laddr = translate(open1);
    let raddr = translate(open2)
    let (left,right) = current.split_root(laddr,raddr)
    let _ = insert(open1, left);
    let _ = insert(open2, right);
split_leaf() 
    let open = self.open_slot(after);
    let key,payload,right = current.split_leaf() -> (K,payload,node)
    let raddr = self.block.insert(right,open);
    let _,child_idx = self.ascend(); //ascend should really return position,child_idx
    self.insert_child(K,payload,raddr);
    self.descend(child_idx);
split_inode()
    let depth = self.depth();
    let (_,child_idx) = self.parent()
    let suggestion = self.suggest_split()
    self.walk_to(suggestion)
    if child_idx > DEGREE/2 && Order::InOrder
        let savept = self.save_new();
        while self.depth > depth { self.ascend() }
        let hop_sug = self.suggest_hop()
        self.walk_to(hop_sug)
        let o1,o2 = self.open_2_slots(hop_sug.direction, savept, suggestion.direction);
        self.swap_open(o1);
        self.current.split_inode() -> (K,payload,node);
        self.insert(o2, node) -> P
        self.ascend()
        self.insert_child(K,payload,P);
    else 
        let open = self.open_slot(suggestion.direction);
        while self.depth() > depth { self.ascend() } 
        let node = self.current().split_inode() -> (K, payload, node);
        self.block.insert(open,node);
        self.ascend();
        self.current.insert_child(K,payload,node)-> child_idx;
        self.descend(child_idx)

alright some gripes with this
1. they move the walker, thats an unncessary side effect imo and id like it not to
2. child_idx being 0..DEGREE is an assumption i dont really like. Id rather have the node return a median child index and use that instead of DEGREE/2.
3. ascend returning the child_idx would be nice.
4. i wonder if a more general binary_split and tri_split would be cleaner? maybe not
5. all the split functions should take a param, indicating the number of children that'll go into the left child. That changes the ordering bits for in-order. 



# Review
Ok lots to read. 
walker.rs
- node is a bundle of associated types , K,V,P,Payload, Degree:usize, Stores_parents:bool. 
- Trait hierarchy
- Node -> Splittable Node -> 
- NodeCursor<B> -> NodeWalker<B> -> NodeWalkerMut<B>
- TreeWalk<NW : NodeWalker, B> -> TreeWalkHelper<NW : NodeWalker, B> -> TreeWalkMut<NW : NodeWalker, B> -> SplitWalkHelper<NW : NodeWalker, B>
- TreeWalker<O,NW> impls the whole ladder using NW::B, per ordering.

Lets see if i can justify each division in this ladder of traits
Node vs Splittable node - trivial
Node Cursor x NodeWalker - node cursor saves perf by not tracking state
NodeWalker x NodeWalkerMut - need to ascend to iterate nodes in order, but dont necessarily need &mut
NodeWalkerMut - mutable operations require walker state. 
TreeWalk<NW,B> - vessel for functionality we provide using our TreeWalker<NW> struct. 
TreeWalk x TreeWalkHelper - treewalkhelper is not generic over ordering, it has to be impled specifically for each ordering type we define. Treewalkhelper gets to be impled once using treewalk, its where most of the complexity lies so that saves us a lot of code. 
TreeWalkMut - functions that require a &mut B, TreeWalk alone doesnt. 
SplitWalkHelper - hides functionality from the user, helper functions for splitting nodes
SplitTreeWalker - functionality for splitting nodes, subtrees, and blocks, requiring a node to be splittable.

Hoo boy ok so its complex but not overly complex damn. 
Neat interface division - since treewalker is our struct it doesnt impl nodewalker, so the consumers functionality is hidden.

Now - growth via splits vs growth via insertion. 
lets consider the insertion case first. 
Our first block starts empty, the users structure needs to handle first insert and create a root node. So we need a create_root, id think , but its not here.

Afterward theyll want a child before and after it, for a binary tree. 
The block and walker may store traversal data (root).
We look left and trigger a grow and spread. 
Our current position needs updating, as well as various bits of state.
The root will still be at 0, so we need to move it right 1, which triggers more fixup.
Then we insert a child node to its left. the consumer will want a &mut MaybeUninit<Node> and a P pointer pointing to that address.
They write their new node in, its prewired to the parent...how? 
they mustve had to call insert_child( position to insert at ) on the walker, and the node supports insert_child. 
insert child is logic provided by the consumer, we should ask them to panic if a child would be overwritten. 
Since we dont know what data is associated with that beyonds a Key and a Pointer, we also take payload, which can just be () if the node's inode type doesnt store values. 

TreeWalkHelper helper functions : 
reparent children - if the node stores parents, when the parent moves, repoint its children to its new location.
reparent run - reparent children but using a noneslide instead of a entirely new address.
adopt node - idk
swap current (open) - swap current node to open slot. swap fixup is used to fix any state storing the current nodes position.
fixup( none slide, far_short?) - ns fixup, in the in-order case where a child split invalidates the ordering of the tree far_short is true so it accomodates that. 
apply_slide - apply the none slide, physically move nodes?
walk_to_anchor - use the suggestion from treewalk to traverse to the anchor point of an insertion for a child. 
back_from_anchor(levels) - ascend levels times, used after walk_to_anchor
open_after - open a slot immediately after the current node (i dont think thats possible to guarantee tho).
open_suggested - use suggested to open a slot 
hop_current - in order minutiae, if a child is inserted in the first DEGREE/2 idx, the parent is now in the wrong position, so it needs to move. 

SplitWalkHelper Fns
Open Split Slot - use suggest split from treewalk to open a slot
open_two - open two slots. 
split_child_here - split current node child_idx in two, child specified is left, next goes in idx+1. 
split_into_open : using an existing open slot, split child_idx into it. 
promote_new_root : make a new root, old root becomes child_0 of new root. !should probably return the position of the new root. 

public interface of TreeWalkMut and SPlitTreeWalker
insert_child, remove_child,
split_child, split_root 

## Initial thoughts 
treewalkermut - the block needs to start with an initial root node i guess, since we're not facilitating inserting a initial root. SplitNode gets that but not Node...
and split node's isnt intended for the first root, even though we need to construct that by default. 

create_root() -> Self on node would be good...
split_root(&mut self) -> (Self,Self) would let the root and inodes differ. 

also theres a *ton* of code dedicated to doing fixup stuff. 
Makes me want to force slide_none to take a callback arg and do it manually.
how would that look? 
Maybe the fixable trait has 1 function per fixup type. So the fixup trait stops existing. 
Walker's responsibility is to call block's corresponding fixup. 
So treewalker fixup_x calls NW::fixup_x calls NW::state::fixup_x and NW::B::fixup_x. 
Compiler optimizes out the no-ops. 
Better yet - if find_slot applies the fixups, it just has to take something generic over fixable, then call it with the appropriate data afterward. But thatd necessitate passing a &mut F as well as a &mut self to the block/store/etc. 
maybe block fixes up its own data? It is a layer unto itself. 
Then walker fixes its own data afterward. 
I mean i could just default impl some wrappers for the block functions on treewalkerhelper. seems easy and reliable. 

block/blocktrait/blockops are kinda bad names. how about block,treeblock,and treeblockmut? 
oh wait treeblock exists, and its kinda weird, it just specifies a root position. i guess how thats done depends on the mode.
Treeblock isnt depended on anywhere ... 

lets defer that but its worth looking at. TODO. 

Ok so each layer handles its data? 
Local, NodeWalkerMut, Block
Its just one wrapping layer actually then. 

## NodeCursor::State
Lets not do this. Instead if we really want something like this we can provide a default node cursor that just stores position and implements nodewalker. 

List of fixup types : 
GrewFixup
SwapFixup
NoneSlide
TwoSlide

wow thats really not that bad eh. 

so then Fixable would become 
trait Fixable<P : BlockIndex> {
    fn grew(&mut self, grew:  GrewFixup){}
    fn swapped(&mut self, swap; SwapFixup){}
    fn slid(&mut self, ns : NoneSlide){}
    fn slid2(&mut self, ts : TwoSlide){} // twoslide would be better as DoubleSlide
}

then NodeWalkerMut : Fixable, TreeWalkerMut gets default impls of the wrapping functions

# What next
testing
splitting
testing
bfo
leafblock & inline leafblock
readdress?  cross block fixup? 

tests are annoying, i dont want to worry about compilation errors from them when making changes. 
id rather only link them in when we change something, then archive them after the commit. 


# Did devops / workflow stuff

# Updates for the agent : 
A block intrinsically holds a treelike structure. Graphs cant be trivially ordered, an arena for them and other unordered nodes may as well be a Vec<T>. 
DOA is for ordered nodes. middle insertion requires the ability to get referents and referers of a continuous run of nodes, which requires a tree like structure and a 
traversal state which can be used to track the referers of the current node while going next/prev in a manner dependent on the ordering.

So - append and prepend push front/back are in actuality still just insertion before/after the first/last element, push_front and push_back are the wrong signature. 
Its all middle insert. But the way they spread is dependent on degree - it'll be complex, we'll defer them for now. 

Mode determines store so Mode becomes Mode<P,T>. 
Block needs to hold an ordering so it can bound walkers over it that do insert/removal to a matching ordering. 

NodeCursor, NodeWalker, and NodeWalkerMut will be impled on some struct or structs defined by the consumer, which will mask the node operations so we don't have to know if node is a union/enum/etc.
NodeWalkerMut will have to have an associated type for the 'payload' it gives to insert_child(), B Trees store 1 value per key whereas Binary trees store none and B+Trees store them but only on leaves. 

The merit of a node cursor vs node walker is that a node cursor may be stackless even for trees that dont store a parent pointer, at the cost of not being able to ascend. 

TreeOrdering is redundant, all the orderings are tree orderings now. 
T as the generic type Block contains can be replaced with N for Node. 

## Review of agent work 
1. the double grow case of find_slot - just panic, logically impossible to not find a space in BUDGET spaces when we're inserting a none on every other space. 
2. cleave and spread would be handy to have in addition to cleave and rotate. 
3. treeblock could use fn cursor in addition to walker
4. why order ops? Why not just make treewalker generic over O and have the struct keep O as a phantom data? Or project it from B and do specific impls for each ordering? 

# Generic param flow

struct Block<N,Mode,Meta,O> : Generic over Mode, T - 
trait NodeCursor<N : Node, B: BlockTrait> : Uses block to dereference stored pointers, goto child. impled by consumer. no prev/next. useful for immutable lookup. 
trait NodeWalker<N : Node, B: BlockTrait> : NodeCursor  - capable of ascend. 
trait NodeWalkerMut<N: Node, B: BlockTrait> : NodeWalker + Fixup - Tracks state which may need fixup when the treeblock mutates. impled by consumer on a struct. 
    allows mutation of node. holds &mut B. 
struct Walker<NW,O>(NW,O)
impl nodecursor, nodewalker on Walker where NW : NodeWalker, Node Cursor, etc. 
impl nodewalkermut as well when NW: NodeWalkerMut. 

trait OrderedWalker<O> : NodeWalker { // specific impls for each O
    prev, 
    next, 
    insert_pos(child_idx, before/after subtree) -> RelTo(pos) //faster than always descending prev child rightmost. 
}

impl on walker<NW> for each ordering where NW : NodeWalker

trait TreeWalker : OrderedWalker<O>
    impl where OW : OrderedWalker , B::O = OWM::O
    fn lookup(&mut self, &T::K) -> TW

    impl where OW : OrderedWalkerMut
    fn lookup_mut(&mut self, &T::K) -> TWM
    fn insert_child(&mut self) 

trait SplitTreeWalker : TreeWalker where T : SplitNode

considerations : 
construction : 
Block::cursor<C : Cursor>(&self) -> NodeCursor<C,O> which impls NodeCursor
Block::walker<NW : NodeWalker>(&self) -> Walker<NW,O> which impls NodeWalker
Block::walker_mut<NWM : NodeWalkerMut>(&mut self) -> Walker<NWM,O> which impls TreeWalkerMut

So everything needs to be constructable from a & or &mut B. 

# Constraints
Ok i think i see why ive been struggling
Middle insertion *requires* a way to get the referrer and referent for a node which is being moved, as is necessary to update them. 
If the edges are 1 directional parent->child like, we need the parent, if theyre bidirectional, we need to update both parent and children. 
Append/prepend never have to update any, theyre fundamentally just a slab allocator, they maybe dont belong in the crate, but lets leave that aside for now.

In the case of a treeblock, referers are parents, referents are children, unless theres backptrs. Walker is how we get the nodes related to a node at a position, we have a precondition
that the walker has to get to the node from the root and track some state, in most cases, but not necessarily. 

A tree can exist where there's no state necessary to update it - the node fully encapsulates all the information necessary, like a plain old binary tree with no rebalancing, or a graph.  

so the uniform/pluripotent/fixedroot blocks dont really make sense on their own. Append and prepend dont require any of the complex machinery in the crate, theyre afterthoughts. Itd be another story if they supported middle insert and just werent optimized for it though, but i have a hard time thinking about how a structure could even take advantage of that. A Btree would have to prewire empty nodes and double its size, putting all the empty ones on one side... may as well be an S tree? idk anyway..

maybe instead of block being the 'idk anything' its a graphblock. treeblock is a specialization of that. the graphblock needs some way to get the referrers and referents for any position within itself, potentially taking in a third argument (the walker , in treeblock's case). 

I suppose even graphs have walkers. And it does serve to mask the node operations. so the defining fns would be get/set/remove/insert referers/referents  + len. 
the treewalker is a special case where an ordering is imposed in addition to that, and referers.len()=1, except for the root. 
so ordering is only a property on a walker, walker is the param of block - reverse of what we've done. 

I do want a specific walker impl to be associated with a concrete block type, but if the concrete type handles splitting/inserting/removing, i think the walker can be generic over the rest of the parameters in B besides T. `MyWalker walks Block<MyNode>` so to say. 

So then, `Mode<Order>` ? Or is walker whats generic over order? 
If walker tells us where to insert things, before or after a given occupied position, order belongs on walker. If treeblock decides that, and just uses walker to goto positions...
preorder- prev := childidx == 0 parent else prev sibling's rightmost descendant
inorder - prev := childidx == degree/2 parent else prev sibling's rightmost descendant
postorder - prev := childidx == degree parent else next sibling's leftmost descendant??

so treewalker has insert child, which, depending on child_idx and degree, walks to *a position*, finds/makes an open space *before or after* it, then puts the child there.
i think this got tricky in the past because splitting requires upkeep, we can't rely on the consumer to point the parent at the child afterward if split may have to recursively split parents and maintain ptrs.
or can we? 

if split_position just gave us a position to split a node into then left the consumer to fixup their nodes internal refs, things do get simpler for us. 
If thats the case, walker is a multi tiered thing - Ordering<Walker> in a sense. Walker provides us the ability to access fields of the nodes like child and parent, ordering gives semantics to the positions of
those things. 

So we have BlockWalker, NodeWalker<T:Node> : BlockWalker, and TreeWalker<NodeWalker,Ordering>

BlockWalker {get referents/referers, current, position}
NodeWalker {const degree, get children/parent?, is_leaf, is_root(), lookup(k)->usize, descend(usize), ascend} //maybe the missing function is 'first/last(child_idx)->P' to go to a subtree boundary? 
TreeWalker<O,NW> {prev/next, boundary(child_idx,before/after), first, last} // auto impled. 

NodeWalkerMut<K,V,P,CD> { set_child, set_parent, insert_child(child_idx, position : P, payload:CD), remove_child(child_idx) } 
TreeWalkerMut<O,NW>{insert_child, remove_leaf}
SplitTreeWalker<O,NW>{split_node, unsplit_leaves}

does that provide any way of dealing with the root for a split? I dont think i can get out of updating ptrs tbh but making it generic over ordering helps.
a split also requires extensive updating of children so 'get child position' isnt the full story , its just the interface given by a Ordering specific tree walker. 

regarding insert_child - 
in postorder itll be faster to go to the previous child and go last(), whereas in preorder itll be faster to go next child then prev(). 
in order is equal in both cases. 
so 'between' i think is better than first/last. 
for a node with no children though, where do we insert? in postorder, itd be before parent, in pre and inorder, its after parent. 
i guess insert is getting (child_idx, relto) , so we could just do boundary(child_idx,relto) and let the specific impl figure it out. 

boundary(after,5) -> (relto, P) : 
in order :  
    if idx == degree/2 { before, self.pos }
    else if idx == degree/2 + 1 { after self.pos }
    else { self.child[idx].last() }
preorder 
    if idx==0 {after, self.pos}
    else if idx < len - 1 {before, self.children[idx+1]}
    else {self.last()}
postorder : etc.

## Review
ok actually middle insert moves a continuous slice of some elements, which are navicable via next/prev on a walker with an ordering that ties some logical ordering to the physical ordering.
Either the nodes are 'fixable' without any walker state, or it requires a tree. 
So graph block is just a walkerless block, i guess - one where prev/next dont exist, we just wrap node functionality, and a node contains all it needs for get_referrers/get_referents. 

for each position in the none slide we can just say 'for p in ns { for referer in block[p].referers {ns.fixup(referer.referents().find(|x| x==p))}}' or something. 
an ordering becomes necessary when not every edge is bidirectional. 

nodewalker doesnt extend blockwalker, blockwalker is actually graphwalker, and it can be impled by the consumer.
node walker... maybe doesnt hold a & or &mut block but just stores a usize. 
So if we do the treeblock functionality in `treewalker<nodewalker,O>` ie insert,remove
Treeblock::walk(&mut self) -> TreeWalker<nodewalker,O> ?
Or is it MyTree::get(&mut self, key) -> &T {
    TreeWalker<MyWalker,O>::new(&mut self.block).lookup(key).current().value(); //probably more verbose than this. 
}

Would be cleaner if the block could say 
```rust 
block.lookup(&self, key) -> Option<T> { 
    let w = TreeWalker::<Self::NW, Self::O>::new(self.root_pos());
    w.lookup(key)
}

...

MyTree::get(&self, key) {
    self.block.lookup(key).map(|t| t.get_value(key))
}
```

so i'd like the interface to lie on the block. 
the treewalker should be constructable by the block from a &self, as should the nodewalker, and the treeblock needs to give root_position() and blockdata.
alternatively, block.lookup returns a walker. solves most of the hairy cases. treewalker can be the interface then.
but block.split needs to consume a walker to know where to split at still. 

So lets collect the changes im gonna make.
define traits: 
NodeWalker, GraphWalker, TreeWalker, NodeWalkerMut, TreeWalkerMut, GraphWalkerMut, 
TreeBlock {fn lookup, fn root_pos} where T : Node

Update Block: 
drop O, instead we're generic over a Walker type. 
actually, graphs arent really... ordered. so idk if they fit either. 
its possible to do em but there isnt really a point.
i think we're trees only for block.
so append and prepend either support middle insert or they dont exist, i guess. 
idk how we could always append nodes that are greater than the previous one tho. 
lets just scrap em. pluripotent does the job.
when leaf block becomes a thing itll be a job for that. actually wait for sorted data thatll split right over and over... every degree splits we'll have a parent split. 
or degree/2. 
so what we'd actually want is not to just put empty space at the end, but bias it towards the end...
1 empty space after the root, degree/2 spaces after the degree+2th space, ... just think how a btree that only appends grows. like bfo. 

ok so append and prepend are valid but not what i thought they were, and also are complex so specifics later .
we wont be pushing back, we'll be inserting after last repeatedly, which is basically equivalent, but we *will* have a prior node to position ourselves after. 
anyway, block is generic over T, mode, ordering, and nodewalker. 
this isnt leafblock, thatll be a separate thing, so we can assume T: Node for block. 

so we're not dropping O, we're adding NodeWalker, and internally using/returning TreeWalker<O,NW>. 
Both O and NW are phantom data on the struct i guess?
They need to be on the trait, but theyre not associated types. Maybe TreeWalker<O,NW> is the GAT for the trait?
Then idk if it needs to be phantom data on the struct. maybe not. 

# Design notes
- Generic params for traits vs associated types 
    - params are appropriate when the implementing type is *not* also generic over that param. 
    - associated types are appropriate when other things may want to know the ... associated type, and when a struct's generic params include it.
- Bounds on generic types on structs
    - generally not appropriate, besides structural stuff like Send/Sync/Sized when necessary
- Mutability Trait Splitting
    - appropriate when the implementor is expected to hold a reference that may be immutable/mutable.
- if something needs a generic param it either needs to be implemented 
    - as a generic on the fns
    - as an associated type of a trait
    - as a generic of a concrete type. 
    a trait cant be generic over something that is neither an associated type nor a param of the concrete type...

# Fixable scope — what fixup can't cover (design note, deferred, AI Feedback session)
Pressure-tested whether `Fixable`/`Fixup` (address-only: `fix_p`/`fix_v` + `affects_p`) covers everything a block/walker might carry.

Note left in notes/doa.md (newest on top, under "Fixable scope — what fixup can't cover (design note, deferred)"):
- Fixable is pointer-only; latent scalar gap (distances, cached shift) — recompute, don't cache; possible generalize-Fixup escape hatch.
- Aggregates are consumer-maintained; treeblock must surface the structural path; arena auto-split must surface structural changes.
- Extra intra-block P pointers → T: Fixable<P> + bidirectional edges + a graph-fixup driver to generalize to graph-block.
- Disproved: BFO tier boundaries (covered as phys or counts).
- Optimization question deferred - Fixable::applies(&self, fixup : SpecificFixup) to elide unnecessary runtime checks. 

# Checklist completion: 
- fixup is mostly working on P's, id rather have it on usizes.
- ancestry can be generic over O, lets us make some optimizations - in order and postorder will have a sorted ancestry, so we dont have to check 'affects_p' for every single one.
- ask questoin about Self : 'walker on treeblock. 
- treewalker no longer needs to be generic over O since the treeblock its generic over is - its redundant. 
- ask question : when is it worth splitting a trait into a const and mut variant? TreeBlock has type W and WM now, 
which i dont mind, but a hard rule would be nice. Is a treeblock mut necessary or good? 
- should insert root maybe not exist? its a bit of a smell i think. new should just init with an empty root. so TreeBlock::T should be default? 
- regarding the O on the non tree blocks - should there maybe be a Sorted : Ordering, then TreeBlock requires O:TreeOrdering? 

# Checklist
- fixable trait
    - add block data and walker data to block and walker respectively
    - bound them by fixable
    - create default metadata types - ancestry, root, height, depth, 
    - impl fixable on them
- walker
    - step by step add what walker needs to support treeblock's minimal functionality
    - treeblock needs insert_child, remove_child, insert_root, tbh thats a good start. 
        - maybe the block primitives should be alloc/free then treeblock is insert_child etc. just a thought. 
        - we need a lineage for those fns. maybe instead of having them on walker we can have a fn on treeblock that consumes a walker and returns one. 
        - all the walker really has to do then is...walk. and mask node functionality like parent() and set_child(). 
- split walker/ splittreeblock
    - needs split_child, split_root, split_at / split, 
    - 
so, insert_child(w : Walker, k: Key, child: T) where Walker::WD : Position {
    parent_pos = w.position();
    assert!(w.has_space());
    child_idx = w.lookup(k);
    let depth = w.depth();

    //go to previous node
    if Some(idx) = w.children().seek(child_idx).prev() {
        w.descend(prev);
        w.descend_rightmost();
    }
    else {
        w.descend_leftmost();
    }
    pos = w.position()
    found = w.block.find_slot(pos,after)
    found.grew_fixup(&mut parent_pos)
    found.grew_fixup(&mut w)
    //perform the slide
    let open = walker.slide_none(noneslide); //walker is fixed up internally
    found.ns.fixup(&mut parent_pos)
    let v = w.block.insert(open, T);
    w.seek(parent_pos);
    w.insert_child(key, v)
    return w
}

# Treeblock
I guess this needs to be a trait because it needs to be implemented various ways depending on ordering over specific structs `Block<Uniform>, Block<Pluripotent>...` .
If we just do pluripotent, uniform, and anchored, thats 9 impls. We'll start with uniform i guess. 
if those 3 were unified by the sparse trait would it be different? Maybe... lets interrogate the split logic. 

actually the latest split function works regardless of inner offset right? 
So how the walker partitions the block is up to ordering... maybe i should just do one first so we can see. 

Also fixups - if our node functions are gated behind the walker impl, set child/parent...
treeblock.insert<W>(&mut self,k,v) ...
treeblock generic over the walker of itself? 
The walker holds &mut B though... walker.block.do_stuff()->Fixup, then walker.fixup(Fixup)? 
D also needs fixup then? 

So then the treeblocks interface is the core of a tree's mutable interface, walker just navs and updates itself.
Treeblock has insert, remove, split. 

also maybe blocktraitmut should have rotate and spread? 

So what does a consumer really need? They need to impl walker so we can use it within treeblock to perform fixups on the tree as we mutate it. 

To impl walker they need lookup(key)->usize, nav (next,prev,ascend,descend,current), 
as well as is_leaf, is_root, is_full, has_parent_ref, insert_child, remove_child, set_child, set_parent, current_mut
we could also use has_child, has_value
split_child may also need to be there, as well as split_root
we use both consts that can be Yes/No/Maybe as well as fns which return bool. 

## Split Child? 
blocks have to be splittable... right? Maybe not necessarily. Its one way of growing certainly but not the only one. 
if a blocks nodes are splittable, does that mean the block has to be splittable? Yes, all children of a node should be either all in the same block or all in a different block, or differentiated by an enum but thats confusing. 

certainly not all blocks are splittable. 

Ok i think its SplittableBlock implies Splittable Node. Splitting a block requires splitting the root afterall. 
So TreeBlock isnt our only trait, SplittableBlock is on top of that and is impled when `TreeBlock<W : SplitBlockWalker> `

## Walker and Node
Treeblock won't care about T, but Nav will be auto impled for walker when T:Node. 
Nodes defining feature aught to be lookup... then again leafnodes dont support it. 
Its fine though if we dont call it when we're not supposed to, using is_leaf(). 

Node exists to help auto impl stuff for walker, its not a bound of treeblock. Treeblock's bound is walker, which hides node. 

## Separating Treeblock
TreeBlock<O> is impled specifically based on Mode, for the specific block type alias. 
SplittableBlock requires Walker : SplittableWalker and Self:TreeBlock. 
SplittableWalker is auto impled when T : SplittableNode.
I think a subset of walker can be auto impled by ordering when T is Node - ascend, descend, prev, next, current. 
Nah we still need the walker data for all that. We can impl it if WalkerData impls Ancestry, and when it doesnt, but thats specialization... impl 2 ancestries, one relies on the node one doesnt, bound on Node::HAS_PARENT? 

## Fixup
we need some trait Fixable for any arbitrary data that could be affected by any of the tree ops that hand back something that impls fixup, so that it can be applied to the data to keep it up to date. Itll be a bound on the walker and on WalkerData, as well as BlockData. 

# Simplification? 
would moving storage into just... block, simplify things? 
a type is data with a fixed name and structure
a trait is useful when multiple types of data should have similar functionality
the split makes sense for vec/vecdeque i think. 

what about when you want one data structure to have different distinct names and functionalities?
phantom data right? 

what if you want one trait to have multiple distinct extensions - say youve got a trait that has some 'data' field, as well as a 'push(item)' , 'get(idx)->&item', and 'pop()->item'. the trait on its own doesnt do much, but on top of that you could build a stack or a queue. thats multiple impls on a struct that has some base impl. 

but what if we're blind to the struct, we just have `'pushable<T>'` . any trait extending it also has to expose its underlying interface, which we dont want. so we compose over it? `Queue<P : Pushable>`? or a Q with get_inner(&self) -> Pushable where Pushable is an associated type? I guess the difference is if different types of pushables are allowed. 

For btree, i think the full composition is 

```rust 
type MapBlock<K, V, P, const CAP: usize> =
    crate::block::Block<'static, BNode<K, V, P>, P, VecStore<BNode<K, V, P>, CAP>, Uniform, BTreeMeta<P>>;

pub struct BTreeMap<K, V, P = u16, const CAP: usize = 4096>
where
    K: D + Copy + Ord,
    V: D + Copy,
    P: BlockIndex,
{
    block: MapBlock<K, V, P, CAP>,
    len: usize,
}
```

if store becomes an associated type of each block mode, that falls out.
but `block<mode>` needs to be a concrete type.

really uniform,append,prepend, etc. as traits are pointless because we won't have multiple structs implementing them, theyre unit types containing block. 

then we have the sparse trait or whatever that they can implement for code deduplication. 

so the traits for a block are more or less, splittable, push_front, push_back, sparse
uniform, pluripotent, and fixedroot are all sparse and splittable but in different ways
push front and push back are append and prepend as well as pluripotent. 

treeblock should be impled for uniform, but uniform does have to be a concrete type - should it be `struct UniformBlock(block : Block)` or 
`type UniformBlock = Block<UniformMode>` ? 
The former loses the block and blockmut methods. I like the flexibility of 2 also, it lets me take different generic args for different kinds of blocks. 

`type AnchorBlock<O : Ordering> = Block<FixedRoot<O>>`
`type UniformBlock = Block<Uniform>`

also probe/walker can be composed into 
`Walker<WD,B>{wd : WalkerData, cursor : &B::Cursor}` and `WalkerMut`, instead of 4 different ones we get 2, Walker is just a probe where wm is `AncestorStack(Vec<usize>)`, probe is one where wd is Depth+TreeHeight. 

We're getting ahead of ourselves, TreeBlock first.
Since we put meta on block, treeblock is a type def.
`Type UTreeBlock<O> = Block<Meta=RootPos,Mode=Uniform>`,
`Type ATreeBlock<O> = Block<Meta=RootPos,Mode=FixedRoot<O>>`

then we define a trait `TreeBlock<O>` and impl it for the various treeblocks. 
`Walker<B: TreeBlock>` defines new(tree : &B) -> Self, and WalkerMut<B> defines new_mut(tree: &mut B) 

hmm still need to fit blockcursor into this... must i though? Why cant walker just store usize + &B ? 

in the course of walking itll pick up state linked to the tree, that needs to be updated when the tree is updated. so theyre linked. I think though, the block interface may be where we want to 'end' the crate. its functions provide the necessary interface to keep any state the walker may hold up to date, but we cant impl or even define walker, unless we want to define every possible walker, otherwise the consumer cant. 

perhaps we define the trait? as well as ancestor stack, height, depth, useful bits that could be used in metadata... maybe maybe not. 

split functions then are not on the walker but on treeblock - ordering sensitive splits. 
were not concerned with maintaining a walker across a split, they take self and return 2 blocks. 

is the node file necessary? Its only used by walker. i suppose if the trait stays so can the node traits? But is there a point? Well, the split needs to be able to update ptrs (off midpoint), so we need a way to goto a nodes parent and to update its children, and goto a child and update the parent. 

so node needs get/update children / parent, treeblock needs split(self), since splitting requires fixup that means it needs the ability to construct a walker. It can take a callback that takes &mut self and returns a walker, to navigate, find the split point, drain the lesser sized half into a new vec then build a block from that, move its excess onto one side while updating their parents, then move the rest to their rotated position and upate the translator. 

## What should walker contain? 
i dont see the point in hiding block interfaces from the walker impl. 
we're already making consumers implement the walker using the block, so if having a block(&self) -> Self::B lets us auto impl methods thats just convenient. 

we could also have a FixupSelf(&mut self, f : Fixup) that applies something that impls fixup to whatevers in the walkerdata. Or have walkerdata be a trait that impls Fixable that works with all the fixup implementors in the crate. 

## Node parentage
If we always use walker to get a nodes parent, then node and walker are impled by the consumer, we dont need to care about parent on the node type. just children. the walker uses the specific impl. nice!

if we cover getting/setting children in the same way, we get rid of the node trait almost entirely. 

so walker needs a 'has_children' function that can tell a consumer if the current node has children/is a leaf, as well as set_child(usize,p); 

# Splitting working!
also spread offset is dead, its unnecessary since rotations arent simply spreads with offset 1 when src is >MIDPOINT. 

## Updated doa review
blockbasemut has too much stuff. find slot, etc. 
also split block? doesnt belong there. only stuff common to all block modes ie remove and swap. 

append should only have push back, prepend only push front, uniform gets find slot etc, fixed gets find slot but neither expose pin, they set it on their own .

# Vaddr Wrapping Note
if cap >> shift >= len , we've overlapped vaddrs (bad). 
So push front and back need to check that ptr::max >> shift < len. 

## Blocks...
Uniform, pluripotent, append, prepend...
Fixed root, not fixed root 
Splittable, parameters, strategies, store types, max capacity

too much to juggle. 
Block Base
get : &T,  v2p, p2v, occupancy, len, capacity, max_capacity, cursor , vget, translator, from vec, into vec.

BlockBaseMut 
get_mut :&mut T, remove, swap, swap_open, get_mut_disjoint (require ptrs sorted)

Uniform: 
ordering is irrelevant
find_slot, slide_none, insert, split_at

Append: 
push_back

Prepend: push_front

Pluripotent : 
ordering irrelevant, root slides 
push_front,push_back,find_slot,slide_none, insert, split_at

`FixedRoot<Ordering>` : 
root always lies at a certain physical and virtual position - pluripotent impossible. 
find_slot, slide_none, insert, split


From this blockbase seems complete, but the others can broadly be categorized as having middle insert capability, push front, push back, then either split_at or split. 

the body of find_slot and slide_none will be different for fixed root as well. the 'fixed slot' arg gets removed and is implicitly the root for fixedroot, and none for the rest. 

Is there a point though, to making the mutable bits composable by trait? 

# Been a bit
picking back up, im not sure about the degree of parameterization of the alloc strategies. 
Also i think instead of fixing roots itd be better to have the consumer of the block have to handle whatever 'fixed' points they have shifting in their fixup logic. 
Append/prepend just grow like normal vecs, dont bother filling with none preemptively, just insert 1 none at the end after an insertion. 
This view makes alloc strat a performance consideration rather than a correctness requirement. (outdated now)

push back / front should be equivalent to before first and after last, reversed for prepend. 
pluripotent is the trickier one, inner offset has to be midpoint intially, decrementing by `1<<shift` on push_front. 
Insertion isnt hard, splitting is the question.

Append - take out a section, make a new block from it, make a new block from the left and right too. 
    Right's inner offset is updated.
    Parents of all sections need fixup potentially. 
Prepend - same
Uniform - split in 2, rotate only simple if split is at midpoint.
    otherwise, we need to pull the offending section out, split and rotate, then manually put it in and do fixup. 
    for claritys sake, imagine a 3 bit pointer and a 8 element array splitting at 7 then trying to bitrotate - relative ordering isnt conserved, high elements are interleaved with low.
    since we want 5 and 6 to stay left, we take out 3,4,5,6 beforehand, split the block in 2 and rotate the halves, then paste 3,4,5,6 at the end of the left block dense. 
    Splitting in 3 : actually similar logic as above but we don't put the split off section back afterward. 
Pluripotent : vaddrs > midpoint rotate onto odds, < midpoint onto evens. 
    unlike uniform we cant guarantee our represented vaddr range is centered on midpoint. 
    left keeps its ioffset, right gets a new one.  as long as (offset+vaddr) of the right half is > MIDPOINT rotate intersperses nones. 
    v2p is sub io, shift right, rotate left
    2,4,6,8,10,12,14 
    split at 10
    shift = 1 , io = 2, rot = 0 || shift = 1, io = 10, rot = 0
    2,4,6,8  || 10,12,14
    2=>0, 4=>1, 6=>2, 8=>3, 10=>4,
    with 1 rot its a spread, all of those are < 8 so they double.
    if the right half were io=midpoint instead...? or midpoint.min(split point)
    i think we expend shift first before trying to rotate... 
    once we have though, 0..16 split at say, 12, maps 
    12..16 to have io=12, rotate = 1 
    12=>0, 4=>1, 13=>2, 5=>3, 14=>4, 6=>5, 15=>6, 7=>7? etc.  
    thats ok for uniform because we dont need to prepend but for pluripotent its not. 
    if io can wrap whats our min/max? p2v(0)? so here thats 6. p2v(15) = 15+12 rr 1 = 1011 rr 1 = 1101 = 13
    virtual wrapping is ok but physical wrapping isnt, we want to reject push_front and push_back that exceed the address space. 
    when len == cap we reject push... is that all? 
    when shift == 0 we reject spread
    i mean, sounds good to me... so long as split from..to is no longer than max_cap / 2. 
    if thats not the case then you have to do the trick described earlier for uniform. 
    actually wait tho, rotate wont work right if our ptr is overprovisioned, it doesnt interleave, since shift will be 0 and cap is halfptr::max. 
    io can be arbitrarily high though.
    i suppose a fully shifted-out pluripotent block eventually just becomes a continuous range.
    at that point its like a little uniform that can't rotate because its pointer is too wide. 
    i suppose *something* has to rotate into the spots between them, even if we use rotate like a spread for both sides. 
    i suppose as long as max_cap == halfptr::max + 1, the rotated in vaddrs cant overlap the rotated existing ones...
    so its a non issue? We dont do the even/odd thing, theyre both even. 
    
    what happens if our array - while physically ordered, the addresses wrap over max, and we rotate? 
    addrs = 12,13,14,15,0,1,2,3  (io=12, r =0)
    0b1100 -> 0110 = 6
    0b1101 -> 1110 = 14
    rr1 : 6,14,7,15,0,8,1,9  (io=12, r=1?)
    6 rl 1 = 12 - 12 = 0 so good. 
    0 rl 1 = 0 - 12 = 4 so good still. 

    oops that was using rotate right for v2p , it should be rotate left
    0b1100 -> 1001 = 9, -12 = 9, %16 = 9
    0b1101 -> 1011 = 11 , -12 = -1, %16 =15
    v2p(addrs) = 5,7,9,

## Rotation with offset cotd

Translator { inner_offset: Nibble(7), outer_offset: Nibble(0), shift: 0, rotation: 0 }
v  : [  7,  8,  9, 10, 11, 12, 13, 14, 15,  0,  1,  2,  3,  4,  5,  6,]
v2p: [  0,  1,  2,  3,  4,  5,  6,  7,  8,  9, 10, 11, 12, 13, 14, 15,]
p2v: [  7,  8,  9, 10, 11, 12, 13, 14, 15,  0,  1,  2,  3,  4,  5,  6,]

Thats what we want to see. when we add rotation to the translator : 

translator : rot=1, io=7
v     : [  7,  8,  9, 10, 11, 12, 13, 14, 15,  0,  1,  2,  3,  4,  5,  6,]
v2p(v): [  7, 10, 12, 14,  0,  2,  4,  6,  8,  9, 11, 13, 15,  1,  3,  5,]
p2v(i): [ 11,  4, 12,  5, 13,  6, 14,  7, 15,  0,  8,  1,  9,  2, 10,  3,]

what id want to see is everything on the left remain in order with an empty space in between. if elements are ordered physically, v6 is our max and v7 is our min, corresponding to phys 0 and 15.

so a proper split should take 15,0..6 and put them on odds right ? 
no, since 15 is the min of the right side, we want it to map to 0 phys, so io=15. 
as for the left, 7..15, we want them on evens on the left. the wrap point seems to change... 7 winds up at 7 instead of 0. so 7 would have to be our start? 

no p2v(0) is the start, 

so for the right half (v is still the parent, io=7 rot=0)
Translator { inner_offset: Nibble(15), outer_offset: Nibble(0), shift: 0, rotation: 1 }
v     : [  7,  8,  9, 10, 11, 12, 13, 14, 15,  0,  1,  2,  3,  4,  5,  6,]
v2p(v): [ 15,  2,  4,  6,  8, 10, 12, 14,  0,  1,  3,  5,  7,  9, 11, 13,]
p2v(i): [ 15,  0,  8,  1,  9,  2, 10,  3, 11,  4, 12,  5, 13,  6, 14,  7,]

what we want to see is 15 at the left, 6 at the max. we do get that. but...
the evens odd bit isnt as i expected.
oddity - rotate cant put anything between 15 and 0 . so while this op makes space,
its not quite even. its not equivalent to a spread. good to know. 

and the left half
Translator { inner_offset: Nibble(9), outer_offset: Nibble(0), shift: 0, rotation: 1 }
v     : [  7,  8,  9, 10, 11, 12, 13, 14, 15,  0,  1,  2,  3,  4,  5,  6,]
v2p(v): [  5,  8, 10, 12, 14,  0,  2,  4,  6,  7,  9, 11, 13, 15,  1,  3,]
p2v(i): [ 12,  5, 13,  6, 14,  7, 15,  0,  8,  1,  9,  2, 10,  3, 11,  4,]

tbh i guessed with 9 , its not at all what we want

Translator { inner_offset: Nibble(14), outer_offset: Nibble(0), shift: 0, rotation: 1 }
v     : [  7,  8,  9, 10, 11, 12, 13, 14, 15,  0,  1,  2,  3,  4,  5,  6,]
v2p(v): [  0,  3,  5,  7,  9, 11, 13, 15,  1,  2,  4,  6,  8, 10, 12, 14,]
p2v(i): [  7, 15,  0,  8,  1,  9,  2, 10,  3, 11,  4, 12,  5, 13,  6, 14,]

so io.rl(1) is the new io that puts 7 at 0 and 14 at 15. cool.
wait would the right half have to be that too? 15 mightve been lucky.
yup so left gets io.rl(1) and right gets ... io=old_translator.p2v(len/2).rl(1)
the first vaddr of the right rl 1 basically. 

so vaddrs can wrap, but the physical space is always leftmost = least rightmost = greatest. 
also, the translation necessary to work with rotation isnt as simple as a spread, but it maintains order so long as the split happens at the midpoint physically. 

also regardless of the value of io so long as len <= ptr::max+1 we dont clobber addresses.

## Conclusions for pluripotent
split by spreading until spread is exhausted then split via rotation using the approach layed out previously. 

splitting is .. what does io become if we're doing a basic split on a rotated block? 
weird edge case, but i guess we just need io = v_split_at.rr(block.rot) 

what do we name the non-mid split and rotate? split_rotate_uneven(at) then split_rotate() is midpoint by default. 

oh also because of the wrap point not having any items interspersed between it and 0 after rotate, the math might change. previously i assumed with that method that takin 5 from the right frees up 10 empty slots due to the rotate spreading, but if the wrap point is in the 5 slots, thats minus 1. so the uneven split needs to actually take out n+1 spaces from the dest to be safe.

## Fixup post split
if we let the items go out of order they fit and referential integrity is maintained, but further fixups wont work, because they rely on physical order = traversal order. 

so, say we've got 5 out of 32678+5 items on the odds at the start of our left split child. parent relations still check out, so we can move the items on the right end left to make space naievely. then we move the items on the odd spots on the left to the right end, and we're golden. 

there is 1 problem : inserting the new root for the right half. I think it has to be done before the split to guarantee it ends up on the leftmost slot. we dont have the tree integrity to do a insert after the split until the misplaced high elements get moved out of the left side. 

another note - this is an experiment where io = 8 in the parent
Translator { inner_offset: Nibble(0), outer_offset: Nibble(0), shift: 0, rotation: 1 }
before: [  8,  9, 10, 11, 12, 13, 14, 15,  0,  1,  2,  3,  4,  5,  6,  7,]
v2p(v): [  1,  3,  5,  7,  9, 11, 13, 15,  0,  2,  4,  6,  8, 10, 12, 14,]
p2v(i): [  0,  8,  1,  9,  2, 10,  3, 11,  4, 12,  5, 13,  6, 14,  7, 15,]

note that even though the low half is on the high side, in the right child they still end up on evens. means that we cant assume that the high physical side ends up on odds. 
its phys+io < midpoint, at least when going rot=0=>1 . itd be over midpoint.rr(rot) afterward. 

idk how much it matters. Might need some support for the 'swap left adjacent none to make space at the right end'. like insert but it doesnt insert, it moves. maybe 'compact' is a better term. 

## On the alloc strat parameterization
just because btrees move their root doesnt mean other trees must, dont think its wrong to allow a fixed root thats supported by the alloc strat grow/spread/etc. 

but insert root or split root should kinda imply that our insertions are being done without a fixed root. 

# More Bit Rotation

Goal : rotate when the split isnt at midpoint (P::MIDPOINT or Len/2) 
Also, investigate it when shift != 0? 

so lets do 4 bit pointers first 
0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15

rotate left 1 : 
rot_left (left (0-7), 1): 0,2,4,6...14
rot_left (right(8-15),1): 1,3,5,7,9,11,13,15

so for each item to land on its corresponding physical space, right goes in a new buf and spreads with offset 1. Left either spreads using shift or rotates. 

left (0-7) : 0,x,1,x,2,x,3,x...7
right(8-15): x,8,x,9,x,10,x,11,x,12,x,13,x,14,x,15

so to be clear : 
p2v(p) = (p - oo).rr(rot) 
v2p(v) = (p).rl(rot) + oo 
after first rotate for both : 
rot = 1, oo = 0

the virtuals then would line up with just a rotate, no offset necessary

right rotated left 1 : x,1,x,3,x,5,x,7
left holds too. 

so in the case where no offsets apply, shift is zero, and we're splitting at midpoint, our translator is just rot=1,everything_else=0

## Bit Rotation Off of Midpoint

0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15

not possible, one side will be too large to spread, unless we restrict cap. is that better than 
just splitting at the midpoint then moving elements afterward to fix the tree? 
actually wait a sec, no, its not a problem at all, the off-midpoint elements just fall on the slots in between the other elements. 
so spread is the wrong primitive. 
we want to clone the translator, add 1 rotate to it, then walking phys from midpoint..len 
move each item from old[i] to new[ new_trans.v2p( old_trans.p2v( i ) ) ] 
then from at..midpoint or midpoint..at

wrapping addition due to offset is a spliter - if we had oo=8, for example, we should consider that to fill the right block we're not just using phys, were using (phys + oo) , so the range isnt at..len. we need at as a vaddr and the right edge as a vaddr as well...

## Experiments
i want to make sure this stuff works on an array of 16 numbers, [0..16] . each is intended to be a vaddr pointing to itself, so after any sort of operation we do, we want to guarantee
v2p(arr[i]) == i . the math should act as though 0..15 is our full address space, like we're using a 4 bit pointer, so wrapping_add, rotate, shift, etc. need emulation.

then on that array we want to test if split_and_rotate works with various preconditions - if outer offset is set, if shift is > 0, various values for vstart and vend, inner offset values,
etc. maybe only ones that can be produced by uniform and pluripotent alloc strats...

# Node semantics
Is 'unique' a necessary flag ? 
if a leafnode can take non unique keys so long as vals are unique, then an inode produced by splitting can have multiple identical keys with no values to distinguish them. 
so unique / nonunique have different lookup signatures - non unique lookups are twice as expensive and result in ranges. 
I think try_route results in Option<(usize,usize)> in such a case. 
it also means our current impl implies each key is unique. 

Following this train of thought , could a node be broken down into

Keys -> Unique/NonUnique
Children -> Has/Doesnt Have
Values -> None/Mono/Paired/Children/Paired-NonUnique
Splittable -> binary, degree? 

also, can i define the indoe /lnode traits around being unique/nonunique...? 
Do i define a separate method for update when the key was already there and have insert panic? 


##  Optimizing 
Ive got an agent implementing the switch to `lookup -> (usize, cmp)` instead of `try_route(key)->Option<usize>` , should avoid rescanning the keys repeatedly. 
Also going to not do lazy construction, the btree will start with a root node that it never removes to skip the 'len==0' check in insert. 
Going to abstract fixup none slide out, its not too hard when we know the parent pointer. 

Need splitting before we can do any meaningful testing though, and block splitting to see it shine at large sizes which is where i expect dominance . 

## Block Splitting
Theres a gross bit here - the split_and_rotate thing only works when we can split cleanly at P::MIDPOINT. 
we know the root will be full so the actual split location for pre-order is `root.children[degree/2 + 1]`. Its a root split so a new node gets pushed up into a block of its own, while the right and left halves go off.  
This only happens when the block is at capacity... 

Ok worked example, 3 bit addresses

4-7 rotate_left 1 to 1,3,5,7. 
3-6 rotate left 1 to what, 6,1,3,5 ? bad.
inner offset 1 = (3+1).rl(1) -> 1 so when splitting 
we need to set inner offset to midpoint - split_point, overflow wrapping so 
4-5=-1 , so that 5,6,7 -> 1,3,5. 
left keeps its root which was at 0. 
right needs a new one, which is fine, as the 0 slot will be open because math. 
actually the left side's rl would make it so everything ends up on evens , no offset necessary, 
and since it keeps its root thats fine. cool , saves an op, only the right * may  * need the offset. 
the right half does need a new root, and where it goes depends on the ordering. 
I think inserting that can be a caller responsibility then . 



# Block Cursor
Currently block.cursor yields a store cursor which only stores a reference to the store, and doesnt give access to it.
I need a block cursor that stores a reference to the block, probably with position mapped to a vaddr but not necessarily. 
It needs to yield the block so i can translate and seek using stored ptrs. 
or actually i think cursor just needs to be implemented at the block level, the store is only used by block, so if its cursor isnt useful, best to just move it. 

Ok its at the block level but we still have problems. 
Why is it that the cursor keeps cropping up as a useful utility? Is it because it lets me know when things need to be upkept? Like when we insert and that possibly moves the item the cursor is pointing to? 

I think i need to accept that im being forced into an architectural decision: 
- wrap the methods that can shift the item at a physical address in the cursor
- have the cursor be invalidated in order to perform those ops (they take and return self)

i think ill do the prior. 
regarding the splitting of traits across trait + trait mut , we also have the doubling of walker / probe to deal with .
does the walker store P, usize, or & , etc. 
for now i want find_slot, grow_and_spread, swap, swap_open, and slide none to have cursor variants on blocktraitmut which take a &Mut cursor and fix its position so the item it points to doesnt change. 
then the walker impl for unionnode can just do self.cursor.next() and prev(), and insert doesnt have to worry about deconstructing itself. 

i think the block should switch to taking physical addresses. still support vget and vget_mut() but theyre conveniences that do the translation automatically. 
open slot goes from phys to phys+virt.
the cursor storing phys internally makes fixup very easy , we can actually reason over distances and seek to exact positions from none_slide. 
find_slot-may grow, affects phys ptrs... returns `Option<GrowFixup>` where GrowFixup {shift, offset} and impls Fixup(usize) -> usize. 
slide_none moves items in none_slide, none_slide exists to make fixup possible. 
could impl none_slide.fixup(p) -> new_p , if p was in range it gets incremented/decremented. 
also none_slide.range() -> Range(lower,higher).
split and split_and_rotate could have their own fixup types i dont wanna think about. 

# Remaking walker and node
Ok so the node variants are in, one issue - having the key type be (k,v) means the user needs to know the value in advance, so its not a map. 
try_route could seek by < or <= to get you a range technically, worth keeping in pocket for future. 

desired consumer flow :
```rust
struct MyNode<K,V,P> {
    //defs
}
impl<K,V,P> MyNode { fn map... }

impl<K,V,P> Node for MyNode<K,V,P> {
    type K = K; type V = V; type P = P;
}
impl ANodeTrait for MyNode {
    //defs
}

struct MyTree<K,V> {
    tree : TreeBlock<MyNode<K,V,u16>, Ordering<u16>, Uniform<PreOrder>, VecStore<MyNode<K,V,P>>> 
}
let tree = MyTree<u64,u64>::new();

impl<K,V> MyTree<K,V> {
    fn get(&self, key : &K) -> Option<V> {
        let mut walker = Walker::new(&self.tree);
        walker.walk_to(key);
        let value = walker.current().map(key);
        return value;
    }
}

```

# Laundry List
Ok big changes
Revise Node Trait
Collapse TreePos + TreeNav? 
TreeBlock will be a new module depending on treetraits, holding concrete implementations of the walker and treeblock. 
TreeBlockMut will be a sealed trait that treeblock impls and the walkers depend on for raw block ops.
The Tree's public interface will require using a walker or probe.
NodeIter goes away , replacing it with a plain old iterator, and supporting get_child(i) etc on node.
We have 2 concrete structs - stackless walker and walker. Stackless gets used for probe. 
Each ordering is implemented for each walker type, and specifies methods for prev,next,descend_left,descend_right, left, right, ascend, descend. 

# Value semantics
1 per 'slot' , shares slots with children
1 per node, all slots are children
1 per key, all slots are children
enum/union nodes, all slots are children or all slots are values.
no values

nav doesnt care but inserting children / splitting does. 
if we make each a trait variant, ie ValueNode we have
SlotValueNode
    Node.insert_child(key, i, ptr) //tree doesnt care abt values?
    parent.split_child(i) needs Node.insert(key,i,ptr) but ptr and val are MutExc so we're good
MonoValueNode
    Node.insert_child(key,i,ptr)
    parent.split_child(i) // Node.split_into makes no sense? cant split a single value. 
KeyValueNode
    Node.insert_child(key,value,i,ptr) //each key has 1 value stored with it
    parent.split_child(i) requires inserting a whole (k,v,p) into the parent 
INode / LeafNode
    //parent must be a Inode, child may not be.
    node.as_inode().insert_child(key,i,ptr);
    node.as_leaf()? //not used internally?
    node.as_inode().split_child(i) //makes use of insert (key,i,ptr)

So how do we discriminate an Inode and a Leaf node?
Stored Tag on node
Stored tag on reference
By height

So , this is all done in self.insert_child and self.split_child. 
The walker has to have some way of determining if its at a inode or a lnode. 
Node.try_route(key)->Option< usize > right? 
If the walker knows theres 2 types, instead of T, T::A and T::B. 
So this try_route could return Option( ARef(p), BRef(p) ).
Or if the native type T is an enum, we'd need to support T::As_Inode and T::As_Leaf
We could wrap node.try_route in self.try_route(&self,key) and use that to return `Option<usize>`
wrapping it with a height check.
In RefTag's case itd return an `Option<ARef(usize), BRef(usize)>`, and T has to support as_a or as_b.
In NodeTag's case the raw type is an enum and the walker has to match on it to descend. 

The walkers need a trait to extend to get try_route and as_inode->Option< T::A >
the inode trait thus needs to exist, and be what exposes insert_child and split_child. 

So our node types are 
RefTagNode : try_route -> Node::RouteT
EnumNode -> as_inode, as_leafnode -> Result< Node::Inode > , Result< Node::LNode >
UnionNode -> unsafe as_inode, unsafe as_leafnode -> Node::Inode, Node::LNode
ValueNode -> self.value()-> V, try_route 
PairNode //convenience, key is just (K,V)

i think enumnode and union node arent traits at all actually
also UnionNode vs UnionChildNode are distinct. Is the entire node a union or just its child slot?
If its the child slot, we do child_as_val or child_as_ptr()

# Ordering Problem
OK, the 'in order' and 'root doesnt move' axioms contradict eachother.
ive put some revised notes in node_ordering.md as for how to approach that. 
Block exposes a translated interface over the store
The alloc strat determines how the translator adjusts its parameters by the block's actions.
Does it even need to be a compile time thing then? Cant it be a runtime thing? 
Just a struct with default constructors? 
Since they all support the same actions more or less. 
I think that might be a tiny performance regression but only for push_front... its already there i guess so i can leave it. 

So then - whats the point of tree block? Just a block where the type is guaranteed to be a node with an ordering? 
Where the real interface is exposed through the walker/probe? 
It stores the root and metadata needed for walker and probe construction i guess? 

Ok so right now the tree block passes inner as its generic to the traits which they operate on. 
I think, for now, i should move towards keeping all the walker impls in this crate. Theyre tricky.
The consumer only gets to influence behavior by parameterizing tree node and impl'ing node. 

So ordered node collapses into node.
I want to get rid of NodeIterBase and instead work on exactsizeiter + doubleendediter 
We can make use of a separate trait for ParentPtrNode though, that would make it so the mutable interface just doesnt need the walker at all. 

as for the inner thing, i think its cleaner if treeblockmut extends blockmut and is a sealed trait that treeblock implements, which is how the walkers work over it. 

Also i dont see why treepos + treenav exist and are just subtraits of walker? 

As for inserting and splitting - perhaps 'split child' and 'insert child' need to be supported on the node level, as well as 'split'. 

The tree needs to be valid for us to insert a node so... 
i think we need to preempt the split, insert a node at the correct position, then drain a node into it? 

So walker.split_child(i) : 
    
    //split ancestors as necessary
    if self.parent.is_full() {
        let (_,child_idx) = self.stack.pop();
        self.split_child(child_idx);
    }

    //first we insert the new empty node to the right of child i's subtree. 
    //this is different for bfo though.
    let height = self.height() //maybe depth is a better word than height? 
    self.descend(i)
    let levels = self.walk_rightmost()
    let new_v = self.insert( node::default(), after ) //insert fixes up self ptrs
    while self.height() > height {
        self.pop()
    }

    //for bfo itd be
    //walk to left sibling/cousin
    let mut walked = 0;
    while current.children.len() == 0 {
        walker.left();
        walked+=1;
    }
    walker.descend_rightmost(1); //go 1 level at most.
    walker.insert(after,empty)
    for _ in 0..walked { walker.right() }

    //i suppose the unifying function would just be 'walker.prev()'


    //now we split the child into the new slot, and update the parent
    self.split_child(i, new_v) : 
        self.descend(i)
        self.split_into(new_v) -> sep
        self.pop()
        self.insert_child_p(i,sep,new_v);

    //parent may have to move to sit at correct position now
    //in order : 
    if i <= DEGREE/2
        let h = self.height()
        self.descend(i);
        self.walk_rightmost();
        self.find_slot(after)->NoneSlide
        self.fixup(NoneSlide)
        let v = self.buf().slide(NoneSlide)
        while h > self.height() {
            self.pop()
        }
        self.swap(v) //need to update current but dont have to re-descend. also repoints parent
    //the other orderings dont move. 
# In order tree maintenance

    i seeee yes insert_position needs subtree awareness, insert before child 2 doesnt mean insert before parent.children[2] , it needs to traverse to the leftmost child
    of parent.children[2] and insert before that. likewise, after means after the rightmost child at index. it also means the fixed ' parent goes after DEGREE/2 ' the
    child is probably bunk... say we have a big tree with degree and height 8, and a node at height 7 splits its 4th child to make its 5th, in our existing paradigm
    half of the subtree of child 4 needs to move to the right of parent, and the new child gets inserted directly after parent, before that entire subtree.

    instead, i suppose the parent has to hop over to be before its 5th child's leftmost descendant.

    tldr though - inserting a child can move the parent over other nodes. if child 4 splits into child 4 and 5 and the parent is supposed to be between those, it needs to jump from being after 4s rightmost descendant to after 4s new rightmost descendant after splitting off its own 5-8 children. 5 can take the parents old position as the new children occupy slots 1-4, so 5 has to go after them. so really this is just free space for insert after 4s rightmost descendant, move parent there, new child takes parents old spot.

      also worth noting - we cant walk the tree or do fixups while the tree's in an invalid state. Also, node.split should drain off half the items in a node into a new one so those setters are a
  bit extra, just insert should be enough.
  whats tripping me up is that a root split is 2 new nodes that need inserting - a new root, a new right node, and the left node needs to hop between its median children's subtrees.
  recursive splitting does even more. the tree needs to not be in an invalid state to be able to walk itself to do fixups. if we insert 2 nodes at child medians before touching the root, we risk
  fixup running over the unwired nodes, which is ... a special case we have to plan for. instead of updating parent we'd have to update our handles if either insert's fixup walked over the
  other.
# append and prepend
I think these can be useful / have fixed roots if they grow by doubling. 
[0]
[0,1,2]
[0,1,2,3,4,5,6,7]

items arent moved or spread, we append len+1 new nodes on grow. 
128 isnt the same root node being moved around, its a new node that has the old root as a child.
so growth is equivalent to splitting a root...
so prepend/append dont guarantee a fixed root. 
Tree block wants that though, a fixed root position. it also assumes it can just insert in the middle, and tries to preserve root positioning.
Do pluripotent and uniform have to be split off from append/prepend somehow? 


# spread math fix
for in order on a uniform block using u8s, i want the vaddrs to look like this across growth
[128]
[0,128]
[0,64,128,192]
[0,32,64,96,128,160,192,224]

if 128 is the root that works. its physical index goes 0,1,2,4. 
so not 2i+1, just 2i, but the initial case is wrong (0->1 is not 2x!). 
so then , is our initial offset 128? since 128 has to map to that. 
128<<1 = 0 yes , but shift=1 at cap=1 isnt the earlier formula. 

wait the store starts completely empty, spread doubles len and reserves that space but 2*0=0. 
our init cap needs to be 1.
the default params for uniform rn are spread=bit_width, offset=1<<(bit_width-1), rotate=0. 

Fix : 
initial offset is 0.
initial cap is 1.
initial shift is 7 (for u8)! 
translator shifts left for p->v and right for v->p so 1p->128v. 
But to get a virtual 128 from phys 0 we need offset=1. 
(0+1)<<7 = 128. 
then after spreading to 2p+1, shift decreases to 6? 
(1+1)<<6 = 128, (0+1)<<6 = 64. we lose 0 as an address. 
[64,128]
shift decreases to 5
[32,64,96,128]. root isnt in the middle its at the end. 

i think the pattern i wanted has n=1 as an exception. yikes. logically the first item should be 0.
128 as the offset with wrapping would mean offset has to come after shift? 

p=0 << 7 + 128 = 128
then at cap=2
p=0 << 6 + 128 =  128

[128] , [0,128], [0,64,128,192] 
maybe if offset is stored in physical space
(0+1)<<7 = 128 , 
(0+2)<<6 = 0 , (1+2)<<6 = 192 ? 
(0+4)<<5 = 0, (1+4)<<5 = 160, 192, 224

no dice. i think i need to rely on wrapping then

offset=128, shift= 8 [128 = 0<<8+128]
[0<<7+128 %256 = 128! , 1<<7 + 128 = 0]
[0<<6+128 %256 = 128! , 1<<6 + 128 = 192, 0, 64] 

weird ah sequence. 
0,1,3,7,15,31 2i+1
1,2,4,8,16,32 2i
that works if our initial cap is 2 instead of 1
midpoint_pos : 0,1,3,7,15,31    2i+1
capacity     : 2,4,8,16,32,64   2i
midpoint_v   : 128,128,...
so i need a fn p2v_n ( p, n ) = p2v_n( (2p+1) , n+1 )
this seems like 2^n -1. 
so offset = P::MAX? 
so if cap is 1<< (n+1) , midpoint is 1 << (n) - 1, definitionally
phys is ( pos + ( 1 << n - 1 ) ) ? 
wait do i just apply 2i+1 to the offset too when we grow
128,1,3,7 etc. 
[0<<8 + 128] 
[0+1 << 7=128, (1+1)<<7  = 0] eh nah
[ (0+3) << 6 = 192 ??
what if we start offset at 0
[0+0 << 8 = 0]
needs to start at 1? 
[0+1 << 7 = 128]
[0+3 << 6 = 192] nope but 2i maybe? 
[0+2 << 6 = 128, 1+2<<6=192]
[0+4 << 5 = 128... nope]

i think the only way it works is if 0+offset << shift always stays 0, so offset needs to be 0 at shift=0, 
1 at shift=1
2 at shift=2
4 at shift=4
256 at shift=8. 

[0+256=0]
[0+128 << 7, 1 + 128 << 7 = 128]
[0 + 64 << 6 = 0, (1+64)<<6 = 128?]
[0 + 32 << 5 = 0, (1+32)<<5 = 32, 2+32<<5 = 64, 96, 128 ]
closer i guess? 

what if its one up ? 

[ 0+1 << 7 = 128]
[0+2 << 7=0, 1 + 2 << 7 = 128]
[0 + 4 << 6 = 0, (1+4)<<6 = 64, (2+4)<<6 = 128, 3+4 << 6 = 192]
ok based thats it. 
offset starts at 1, it doubles as shift decreases by 1. 
our initial capacity is 2. otherwise it doesnt work for in order. 
offset has to happen inside the shift. 

notably this growth strategy for preserving root position works differently across orderings. 
preorder with Root always at 0 favors the current offset=0 , translation is pure shift, init cap =1
postorder with root always at len likes offset = fixed (maybe ptr::MAX), offset decreases as shift increases. 
[0=(0)<<8 + 255]
[ 127 = 0 << 7 + 127, 1 << 7  + 127= 255]
[ 63, 127, 191, 255 ] (offset  = 63, shift = 6) but this only really works if we pull offset out to after the shift.

maybe this works if we use rotate? 
( (0+255).rl(6) lol no ).

so preorder then wants
[0]
[0,128]
[0,64,128,192]
so each phys = 2i
each virt is just shifted right one less
offset is 0
pretty dead simple
no inner or outer offset, shift is bit_width, init_cap=1. 
on grow : 
shift -= 1;

for postorder, 
[255]
[127,255]
[63,127,191,255]
outer_offset=p::max
inner = 0
shift = bit_width
spread_offset = 1
on grow: 
outer_offset >>=1;
shift -= 1; 

for in order
[0,128]
[0,64,128,192]
[0,32,64,96,128,160,192,224]
outer_offset = 0
inner_offset = 2
shift = bit_width-1
init_cap = 2
spread_offset = 0
on grow we : 
inner_offset <<= 1;
shift -= 1;

I think the AllocStrategy needs to own the
mutations to a translator based on the event. on_grow, on_push_front,
on_push_back, split (left translator, right translator) (todo that split one
for now) .

uniform doesnt do anything on push_front and back but pluripotent
does. Also, pluripotent has gotta be generic over ordering as well. increments
inner_offset by 1 on push_front, i think thats the only real difference.

# Trait Structure
interfaces
RawBlock(Block(Store,Translator))
TreeBlock(RawBlock(Store,Translator)),<->TreeWalker(TreeBlock)

Block impls BlockTrait
BlockTrait
Store, Translator, BlockIndex, Strategy, Ordering

Theres also 
Node, Walker, Probe

I don't know that ordering belongs on block. 
Also divided on composition vs extension , making block just a struct or trait + struct.

the goal is to provide a TreeBlock that a consumer can just plug their node and walker into, as well as
a raw block interface they can use to define a data-structure-specialized block. 

the raw block methods for insertion can violate treeblocks invariants. 
but stuff that cant should be fine to expose - that goes in the block trait. 

wrapping treeblock up into a trait + struct lets other traits build in top of it without the trait itself caring so long as the impl does. 

so traits only have to carry a generic when their inputs/outputs depend on that? ok...
well we can use the associated types of another trait we take as a bound too. 

# Pluripotent shift & rotate
Complex! only works right if max_cap = p::half::MAX() 
then we'd have to get tz, shift right by it, do the rotation, then shift left by it. 
i could be wrong though. 

# Growth Semantics
I want the block to grow up to its max capacity then stop. 
Its up to the consumer what they do at that point - split or just reject basically. 
It requires cross block work the block interface cant do. 

Insert failing on address exhaustion - technically, this is always a choice. we could just bite the bullet and do the shift. Thats an infallible insert. 
But insert has to be fallible anyway doesnt it? If there's not space? 
Or do we make the parent guarantee there is space? 
I guess the lowest level shouldnt make this sort of decision... so we support try_insert with a budget, and force_insert. 
Or , nah insert just takes a pointer to a None slot, it doesnt grow automatically. looking up a spot happens externally, as does growing, spreading, splitting, etc. 



# Node semantics

The walker needs to be able to get values and pointers from nodes using a key. 
a btree as inodes that store N keys , N values, and N+1 ptrs. 
a binary tree node stores 1 value and 2 ptrs
a nibble trie stores `Either<Value,Pointer>` in each child slot. 

trying to have 1 walker that works over all of this is a bit naieve maybe? 

maybe ENode, UNode, LNode, and INode suffice? 
INode : lookup (K) -> P + value(&self) -> (&K,&V)
ENode : lookup (K) -> `Either<V,P>`
LNode : lookup (K) -> V
UNode : lookup (K) -> unsafe impl `Into<P>` + `Into<V>`; 

and then for each of those, a variant with try_lookup that returns `Option<T>` instead. 
Then theres also self referential nodes, which need updating themselves whenever they move. 

come to think of it , the node is supposed to impl children , parent, prev, next, so that we can 
update those pointers if the structure holds them. 

stuff for later i guess. This node though, is a UNode. The result of lookup has to be `impl Into<V> + Into<P>`;
So these are... what, different bounds on the walker? It does the same stuff, it just changes how it does it.
Also right now it doesnt yield values anyway, it yields nodes which decide what they yield on their own. 

I guess my concern is just, naming and future use? How does that trait structure fanout? 

No actually i think maybe the node shouldnt care about the value at all. 
The only division is whether lookup is fallible or not. 
Leaves are already in their own special block, which the walker doesnt care about because its flat.


# Ordering

So ,carrying on from where the last left off, orderings. 
Say we have a case of [ 0(1), 1(2), 2(3) ,4(4) ] . Each node is value(children). 
This tree is degenerate. 
If we insert say, -1, [ -1(1), 0(1), 1(2), 2(3) ,4(4) ], all the nodes pointers are self referential except the new node. Lets roll that back. 
First, we need to repoint the affected nodes parents to where their children *will* be, then we insert.
So if we know the array is in-order, that means the next node can be either this nodes child, parent if its a left child, or right sibling if our degree is > 2. 
One path would be to ... look it up. we can get each relation from our current node and get their values, then compare them to see which is least. That could work. 
Or , we look a them and just see, which one is ptr.next(). or no we cant cuz it sparse. but least ptr works.

actually though our nearest common ancestor could be the root. so we cant do this locally. 
the walker has to walk by value, for trees that store values in inodes.
So whats the ordering of b+trees who's nodes dont have values? 

the correct answer in the example given would be to at each node, descend to the child, then yield &mut ptr parent for update. 

so whats that look like for a btree? 

leaf1, leaf2, parent1, leaf3, root, leaf4, parent2, leaf5, leaf6? 

but parent 1's values range from the leftmost of leaf1 to the rightmost of leaf3. 
ordering only exists between siblings, not between parents and children. tough.
so.... breadth first? 

root, parent1, parent2, leaf1,leaf2,leaf3,leaf4,leaf5,leaf6 . 

if i were to insert say, parent0, id have to seek to parent1 with the walker, lookup its parent, update the parent1 ptr, then go next in the parent's children - if we run out of parent children, we go to the next sibling, if we run out of siblings, we go to the leftmost sibling of parent's leftmost leaf. 

alternatively if we really wanted in order, we could enforce that the "MIDPOINT" of each node goes back up to the parent. Then i think we get a total ordering. so if N=4 the earlier ordering should have had root at the end. 

preorder puts the parent at 0 in its children, post puts it at the end? 

that works, but now ordering needs to know the degree of the Btree...unless its pre or post. 
so inorder is more like InOrder(usize) ? where usize is the degree of the nodes. How funny. does degree have to be even? for inorder split half the nodes go left and half right... might cause insertion difficulty but i dont think it invalidates it. 

funnnn.

so if i have a btree node, and i want to insert it as the nth child of a parent node, insert has to look up that nth childs ptr (or the last one if its n==parent.children.len) , or take its siblings and ordinality in the parent. 

in all likelyhood that becomes insert_after(sibling) or if child_idx == N/2 insert_after(parent). 

so in recap :
- block and walker need to agree on ordering
- InOrder needs to be InOrder<const DEGREE : usize>
- walker's insert method needs to be walker.insert(node) -> P. 
    - which internally maps to insert_before(walker.parent.children[walker.node_iter.position], node) OR if walker.node_iter.position == 0 if preorder, N/2 if inorder, N-1 if postorder, its after walker.parent()
    - thus, block needs to support insert_before and insert_after for walker, as well as get(P)
    - walker yields nodes in node ordering on next/prev + current. 


# Complicated bounds

Walker, Block, Store, LeafBlock, Node

Inodes.walk_to(key)-> Walker //seeked to current = Node@key or `Option< Node >` if `Node::V = Option<Block::V>`

Consumer holds iblock
Consumer defines things so TreeBlock is Impl'ed for iBlock
iBlock provides methods that do ptr fixup insertions internally.

Consumer holds leaf block
Leaf block has no internal references, no walker needed
Leaf block *may* have external references, takes a walker to another block and updates references. 
Special 'out' for insert_raw to just insert and not do any updating. 

Block itself is agnostic but provides to no consumer facing interface? 
so the specialized forms 
interfaces can uphold their invariants. 

so if blocks interface is entirely private that works right. only the trait is pub. 

walker for inodes needs to support walking over terminal nodes. 
for a b+tree it needs to support height based walking. 
maybe next vs next_leaf? 

idk for a regular ass binary tree if walker is dfo, or in general if values are stored internally,
its a question of the ordering of visiting and returning a value right ? 

Whats our terminology for this... apparently its index nodes vs data nodes, crossed with internal vs leaf.
these are ... probably just different styles of walkers?  

b+tree : leaf = data , btree & binary tree : all nodes are both index & data.
also some intermix them, whereas others store them separately `enum<data,ptr>` vs `struct {val,ptrs}`
this seems to be the complex part of nav'ing a tree generically or defining one abstractly. 

i guess i should define the 'walk' as ' a walk that visits all stored values in order', distinct from 
'a walk that visits all stored ptrs in order' or 'a walk that visits all nodes in order' . 

for feeding a walker from the parent to the leaf block to update as the leaves shift, i want a value walk.
For the parent block itself moving items around internally, i want to visit nodes in the order they physically exist in , and upate their parents. 

OK that helps i think. that distinction. So I was right to enforce an ordering of the nodes in the block. 
The walker's walk order needs to match the blocks node order. manual and insert order are outright nonfeasible for trees. 

Ok this is coming together, so i need walker to take ordering as a generic arg, as well as a block where the ordering matches. 

the walker needs to have the ability to walk either values or nodes. are those distinct walkers ? 

## Squirrel
a hybrid s+tree would be neat huh? Would need a side tree for ptr remapping. 
Keep the internal nodes dense and not storing ptrs, only terminal inode layer stores ptrs, but once the leaves
exceed a certain occupancy they drop the ptrs and become terminal inodes at a fixed position. 

# Tying things together

Consumer creates a tree node type, impls Node for it, and a NodeIter to read its children/values.
    Block provides Walker and Probe if T is Node, otherwise it just provides exact iter. 
    Distinct Signatures if `Block<K,V,T: Node<K,V>>` or `Block <K,V,T: Node<K,Option< V>>` . 
        The default walker takes advantage of that as a signal that K->V mapping is infallible, making it faster.
    Block makes a walker from the root, storing a &mut Block
    Walker's pub interface provides insert_before/after/lookup/remove into the block
    Blocks private interface has insert_b4/after/lookup/remove(&mut Walker)
    Walker provides current_node_mut to get a `&mut Block::T` back out.
    Maybe walker's lookup(K) ... hmm. 

    So how does this fit in with leafblock? I think it just doesnt. leafblock doesnt need it anyway. 
    Its just a block where T ! Node<K,V> 

    Leafblock is kinda special, if its gonna take in a cursor to correct the parent structure when a leafblock splits or moves, it needs to know that the V type of the walker is a PtrUnion.
    The walker needs to be able to distinguish its V. 
    Thats pretty specific to this impl no? 

    Maybe this particular walker type needs to know its terminal nodes values are a union? 
    also worth noting K isnt necessarily the 'lookup' type. For example, in nibble trie the stored type is K, but the type used for lookups is K::Borrow, whereas in a btree just K is fine. So we need an additional parameter. And node can't assume an inode even stores whole keys (it doesnt now which is good). 

    In other trees that store values at internal nodes as well as ptrs, theyre either mixed in (so map will return them) or it'll be fixed in the node. Idk what itd be like IValueNode. 

# Tree Trait
my primary interest is b+ and btrees right now but i want to keep the others in mind - look at tree_traits.rs . right now doa provides 'blocks' for storing inodes and leaves in order contiguously.

crosstalk between the two is necessary. The interface im leaning towards is that either the 'parent' lends &mut ptrs to the leaf block for operations that shift elements around, or the leaf block lends a slice to the parent. drawing the line is a bit tricky. I think the final form of this may be a cursor that strides both and can do modifications that require modifying both in tandem. so i need to build the building blocks for that.

navigating the leafblock is easy, its effectively just a big sorted sparse array.

navigating the parent is harder, its a tree like structure. So i need an abstraction over 'a tree in a block' first.

i think just building it first as the btree in lib.rs is a start, but in doing so I'll end up making a cursor and a node type like already exists in all my other trees. So i want to preemptively abstract that , because I know its worth abstracting.

this is what tree_traits.rs is. the idea i guess is that if i can make a cursor that can navigate any generic tree like structure, thats an interface the btree in lib.rs can use by implementing Node for its node struct, and thus itd be able to make use of some default TreeCursor type thing from block.


# Node Management
the consumer holds the 'node header'. 
internal representation is still a bunch of sparse Option< (K,V) >
so len and cap are invalidated when we grow. 
or, specifically, cap is, len isnt. 
cap is computable from P and the next P. 
in fact, i think we can do the 'free' scan entirely in the parent. awesome. 

this seems like it needs a cross arena cursor. 
i think thats been coming for a bit now. one specific for leafblock / some other pointing block. 
so what does that parent structure need to provide

cursor_leaves
cursor_nodes

maybe cross_arena_cursor? the 'parent' arena's value type must be a Ptr into the child arena. 
we store a physical position in both. 
in the case of this leafblock... this is basically the BTree. 
the leafblock doesnt actually need to provide anything beyond a way to access its None values through the cursor, so maybe a RawCursor? 

parent can more efficiently find the closest empty slot. 
moving items / lending capacity may require shifting the positions of leaf nodes. 
so really what i want is for nodes to support neighbor aware operations. 

lend_next(&mut self, &mut right_neighbor)
lend_prev(&mut self, &mut left_neighbor)
is_full(&self, &next_neighbor)
pack_left(&mut self)
pack_right(&mut self)

not sure how i guarantee 'right neighbor' is actually the adjacent node though. 
with that insert shouldn't have to worry about shifting items, it should assume it has space, find the spot
by comparing with K, and do the insert itself. It doesnt need to report shifts it does within the node. 

theres a nuance though. the nearest 'none' to the insert position may not be in the node. 
So insert , to be safe, should take 2 ptrs. it should be 'insert between', and disallow shifts from affecting
elements outside those bounds. 

So parent : 
reaches terminal node - gets LPtr { Vaddr, len } 

cap = ( v2p(next_v) - v2p(vaddr) ) 
if len = max, 
    if cap == len , easy split in 2, nothing moves we just insert a new header.
    if cap > len, 
        (left,right) = node.split(next)
else    
    cap = node.calc_cap(p, next);
    if cap>len+1
        node_mut = block.get_mut(vrange)
        node.insert(item)
    else 
        borrow_capacity(&mut self, p) 

the parent more or less needs a cursor. 
fn borrow_capacity(cursor_mut) {
    let mut dist = 1;
    prev_dist, next_dist
    let leftward = cursor_mut.clone()
    //check next for capacity
    //check prev for capacity
    //if no, add next_cap to dist
    //if found, move free to front/back
        //front -> move ptr +1; 
        //leafblock shift everything from next to found +1
        //update ptrs (including next)
        //do node.insert
}

## Ownership flow

tree.try_insert(&mut self)
    if root is leaf : 
        skip to self.leaves.root_mut()
    else: 
        nav inodes to find node to put item in - it either goes between 2 nodes or at an end
        the tree thus needs to get to the target node, then step forward 1 if its the last. 
        requires mutable discrete access from block, for ops that take 2 elements. 
    
    itd be nice if the inode block supported iter_leaves(). it'll need iter mut. 
    we can construct a node from 1 sp and 1 next ptr, then use that to insert/measure cap/etc. 
    node works on a slice so that means it cant be held while the leaf block is mutated. 
    its a ref to the parent and the child... so basically just a view. 
    maybe things that cross nodes need to be methods on the block not a individual node. 
    maybe we just have methods on the block that do this sort of stuff taking in &mut SlicePtr<P>. 

ok so parent job: 

# Bit rotation

bit rotation on binary split. 
say we have 4 bit ptrs and our tree is a binary tree layed out in-order.

[1,2,3,4,5,6,7,8,9,10,11,12,13,14,15]
          [8]
         [4,12]
     [[2,6],[10,14]]
[[1,3],[5,7],[9,11],[13,15]]

say we want to split the whole thing into 2 slices, one for the right, one for the left, without invalidating ptrs
[1..=7], 8 , [9..=15]

we can to lay out the elements non-contiguously
[1,0,2,0,3,0,4...]
Then rotate the ptrs left 1.
They were already offset by 1 due to 1 based indexing so theyre currently
[0,0,1,0,2,0,3,0,4,0,5,0,6,0,7,0..]
rotating left is just a doubling, so 
[0,0,2,0,4,0,6,0,8,0,10,0,12,0,14,0,0]... pointers work out. 
left half doesnt even need to rotate actually , just increase its shift by 1. 

right half (minus 1)
[8,0,9,0,10,0,12,0,14,0] = [0b1000,0, 0b1001,0, 0b1010,0, 0b1011...]
rotated left : 
[1,0,3,0,5,0,7] // hmm not quite, we need to reserve the 0 space and it works
[0,1,0,3,0,5,0,7]
thats fine gives us a place to put the new root. 

wait actually no thats not good. the midpoint needs to be the root. we can insert a 0 at the left thats fine...
but the midpoint will be even, and all our new elements are on odds, so i think we're in the clear.

for the left half though...not exactly so. 
we need to add an offset of 1 into the math so all the elements end up on odd physical indeces. 

so tracking this through the sizes of a random block with a u8 ptr
[],                     cap=0, addr_shift=8, rotate=0, v_offset = 0
[MIDPOINT],             cap=1, addr_shift=8, rotate=0, v_offset = 0
[0,MIDPOINT],           cap=2, addr_shift=7, rotate=0, v_offset = 0
[0,M/2,M,3/2*M],        cap=4, addr_shift=6, rotate=0, v_offset = 0
[0,1,2,3,4...]          cap=256, addr_shift=0, rotate=0, v_offset = 0
post max cap split
[0,1,0,2],              cap=128 (incorrect layout for these next 3)
[M],                    cap=1   
[0,M,0,M+1]             cap=128 

wait i see the problem, the root going into each is a new node. we took 1 out and put 2 in. 
0b1000_0001=>0b0000_0011, 129=>3 not 1. 
0=>0, 1=>2. 
so left is both even and full. if the highest was 127, that becomes 254. so an offset of 1 puts it at max. 

so for left new_addr = (old_ptr + 1) << 1
[0,0,0,1,0,2,0,3,0]     cap=256, addr_shift=0, rotate_left=1, v_offset=1
so ptr=0=>phys=2, M=>3. M-1->1. thats a wrapping add i guess for v_offset. 
an iterator will have to start at v_offset and just keep adding until i=v_offset again lol . with wrapping addition.  

and for the right new_addr = (old_ptr-(M+1)).rotate_left(1)
[0,M+1,0,M+2]           cap=256, addr_shift=0, rotate_left=1, v_offset = MAX (sub 1) 

when they split next, the pointers will be interleaved

[255, 0, 128, 1, 129, 2, 130, 3, 131,..] for v_offset=1 (left half)
[128, 1, 129, 2, 130, 3, 131, 4, …, 254, 127, 255, 0] for v_offset=-1 (right half)

so actually i think i dont want to offset the right so things stay off the evens. 
[0, 128, 1, 129, 2, 130, 3, …, 254, 127, 255]

the newly filled elements are the lower ones in that case. 

now Midpoint is free in both to accept a new Root. We need the mapped addresses from the old root and we're good. 

fn virt_to_phys(v , rot, off) = { v.rotate_left(rot) + off } 
question : f(f(v, 1, 1),1,1) = f(v,2,2) ? answer ; no, its f(v,2,1.rotate_right(2))

[0,128,1,129...] means we want offset=128, since the elements above 128 will be empty. 
midpoint = virt 127 = 127.rotate_left(1) = 254? or phys 128 = 256 = 1 ? no its vaddr 64, so phys 128. 
Makes sense i guess, offset.rot_r(1) is easy. 

[0,64,128,192,1,65]... means we want offset=64. etc. midpoint = vaddr 32, rot_l(2) = 128. 

so to offset the empty slots by 1 physical slot we make offset = 1.rotate_right(rot)
fn virt_to_phys(v) : 
    (v + offset).rot_left(rotate) //ex : rotate 1, offset 1.rot_r(1), 128-> 2
fn phys_to_virt(p) : 
    (p).rot_r(rotate)+offset  //ex : rotate 1, offset 1.rot_r(1) 2-> 1+128=129? yup. 

thing is... idk if we need the offset? midpoint isnt at vaddr MIDPOINT , its at vaddr MIDPOINT.rotate_right(rot), which translates to phys MIDPOINT. 

128 will be occupied for a u8 example, whereas 1 wont be. so i guess offset makes it so 128 is free but 1 isnt? thats fine i guess. so the grow and spread and rotate logic is

fn split_and_rotate(self)->[Self,Self] {
    left = self
    right = vec![None;self.cap]
    oldroot = right[0]
    left.rotate+=1;
    left.offset=left.offset.rotate_right(1)
    left.cap*=2
    for i in 0..MIDPOINT.rev() {
        self[i*2+1] = self[i]
        right[i*2+1] = self[MIDPOINT+i]
    }
    right = Block::new(right, self.rotate, offset=0);
    let left_root = node::from_ptrs(oldroot::left_children())
    let right_root = node::from_ptrs(oldroot::right_children())
    left[MIDPOINT]=left_root
    right[MIDPOINT]=right_root
    return [left,right]
}


# Continued.
I think for a first iteration i can just limit the max cap of the parent tree.
But even in doing so, i need to store the capacity and length of the leafnodes. 
so i need a ptr variant for the leafnode type. 
either the data gets stored in the ptr or in the array as a union. 
the parent could be a union over a u16 + len + cap

No other way around this i guess. Its the cleanest solution. 

# Roadmap cotd.

Get a minimal version working for a BTree-forest-like thing
See what i can abstract from the btree into it. 

I think i repeatedly build structure -> refine reusable bits
So Forest
General BTreeMap
SortedVec
LinkedList
NibbleTrie

## Questions rn
How does the partitioned strategy work? 

It only works when paired with a pluripotent block.
A pluripotent block only uses half of an 'address' but shifted so the top or bottom half of the bits combined are empty. 
Append heavy => top bits empty , random heavy => bottom bits empty. 
At high fanout, the 'nodes that dont have leaves' are few
The bottom nodes get 1 ptr, so itd be best if that referred to a continuous persistent area of size M. 
Also the leaves have to be in order. 

Lets think squishy. So 'leaf blocks' are variable sized, internally sparse, and ordered. 
Also, when a leaf block splits, we dont want to have to physically move it, since its big. 
We run into the same random/append conflict we see everywhere else.
Lets assume it inherits that mode from its 'parent' . 

So a random leafnode stores a ptr that shifts to remain stable when the arena size doubles, and when it doubles
the internal space of leaf partitions also doubles. Hmm but shouldnt it be up to the limit? 
we can assume we know fanout or M or whatever, either at runtime or compile time, either way we dont want to 
allocate space for a partition it will never use. 

How about partition size is adaptive in a range? The leaf points at the start of the range. 
Actually lets formalize the microblocks, can call em uBlocks. 
We need a 'tiny sparse array' type thing. 
The ublock stores its len and capacity (u8s probably). 
It can attempt to grow by requesting capacity from the ublock to its right or left, and updating its parent. 

when the partition block 'grows' each block is given more space only up to a limit. 
the remainder of the space is used between them to create more partitions. 
If we enforce that the block headers len is nonzero we can have Option< uBlock > be free. 

Theres trouble with splitting a full block. We dont have space for another block header. It needs to be in a sidearray i think. 

So we'd need perstrategy data then.   A Vec< Option < nonzero u8> > on the side. the u8 can be a generic param on S so its fine for later. 

When partitioned spreads and grows, *some* of the pointers will need updating i think...
idk though... a full node is likely to split, so just leaving the spot to its right empty is fine. The start point
doesnt change. So its the same layout as random but the elements size also doubles?
Whats the point of storing len... to disambiguate 1 block doubling in size from 2 blocks. 
Maybe lazier is better. 

So if we store len+cap , and the tree stores ptr, weve basically just reinvented vec but the storage is contiguous and has neighbors. 

otherwise if i just directly associate Inode at PTR with LNodes at PTR..PTR+M , i skip all that complexity but waste some ram. dynamically sizing things adds pointers but allows for compression of the data...
But leaf nodes are big, not having to store empty leafnode slots we dont need saves a lot of space. And we're 
storing the ptr anyway. 

So i think inline Len+Cap is probably good. 
So what if the header block is counted as sizeof Leafnode. as in our block is a Vec< Option < Enum < PartitionHeader, Leafnode>>>

The partition header is what inodes point to, and stores a len + cap. 
An enum is a bit of overhead though, and logically there's no point in the branch. 
So a union maybe?

Yup a union fits , no discriminant but it takes enough space for both, and i dont need to branch. 
 
## Leafblock

i think this could work as either a discrete type or within block
its very different from block's typical interface though so I think i want to separate it for now. 

The 'header' can be inline in a union/enum, in a sidevec, or in a union over the internal pointer type of the parent, in the inode.

For example, Inode{ keys : _, ptrs : UPtr } , UPtr {internal : u32, leaf : (ptr : u16, len : u8 , cap : u8 )}
but leaves would have to be densely packed. which kidna defeats the purpose of defaulting to pluripotent. 
So inline header is a valid strat, but i shouldnt presume its the only strat. 

## Addressing 

The addressing really is the tough part though. 
If i assume the items *within* a block aught to be continuous and cant be pointed to individually its like a 
pluripotent over [T;M]. 
Its like i want to be able to address 1 item as 2. 

So if i want more address space 
- i extend the parent ptr and link the physical spaces
- maybe i can do some sort of bit rotation using the parent's shift?

A pluripotent block has the limitation log2(cap)+shift >= bit_width/2
if growing and spreading shift decreases
[0,8] shift = 3
[0,4,8,12] shift= 2
[0,2,4,6,8,10,12,14,] shift = 1

if appending it doesnt
[0,8,16,24,32,40,48,56] etc. as cap=>64
each time we grow and spread we free up more address headroom
each time we append we increase the usable space thatll be expandec by grow and spread. 
So a pluripotent can reach AT LEAST a filled len of 1<< bit_width, but can also hit full capacity with both
appends and random inserts. 

so it doesn't have free address space we can repurpose, unless we artificially impose a MAX. 
if we set the max len to 2<<16, then we'll have 16 free bits for a u32 address no matter what. 
Its an artifcial constraint. Thus if we take virt_addr >> shift we get physical , shift that left by log2(M)
and we'll guarantee we have enough spaces. 

So not every physical slot is representable by an adress. maybe one every FANOUT/2 . 
Beyond that, we use pluripotent logic but... we spread out a few times first to free more usable address space? 

So say we start our addr_shift at 6 instead of 4, or 4 at cap 8
[0,16,..112] 

on top of that each address only points to every 4th slot 

[0,x,x,x,16,x,x,x,32,x,x,x,...]

but when we grow and split we want physical addresses 4..8 to stay contiguous, a new empty slice gets put in between. 

[0:[x,x,x,x], 8[x,x,x,x]...]

if we hit strict append, we end up with more spaces than we would have had... but less headroom for random insert.
So i think, this is basically fine grained biasing going above halfptr::MAX, with the drawback that we're going to hit n^2 insert if we're off strategy.

If the tree only grows by splitting though random makes more sense.
A pluripotent can only split and grow 8x, so itd have a max bottom tier size of 256 (u16).
The bottom would have to be random to support enough leaf splits, i dont even fully understand the optimization thatd put all the new nodes on the right yet. 

I think though, pluripotent up to cap then we either 'refill' addr_shift or send it to 0 and readdress in either case is fair. 

itd be nice if we had a way to represent multiple slices as belonging to 1 chunk. 
Why not just the space between 2 parent ptrs? 
That physical space doubles each spread. 
The actual internal rep should be [T;MIN]. Keeps a node together. 
That frees us log2(MIN) bits to use for NodeLen, expressed in multiples of MIN.
so min=4 means 2 bits so we can have a continuous region of 4*MIN T represented by a ptr. 

So with that we end up with 

[0:[T;4], 1:[T;4], 2:[T;4], 3:[T;4]]
if that started as random 0-3 map u8 0,64,128,192

if im sparing the bottommost bits for length (in chunks), i can grow&spread that many fewer times. 
my actual length won't be affected though...

Honestly this doesnt sell me over just doing a Block with strategy random and type = Leafnode with some inline array. 

the pointer solution encodes capacity but not length . 
# New Roadmap

The 'final' version with the adaptive blocks and arena is really complex, i want to try something more reachable first.

- preliminary changes - 
    - unsigned indexes allowed, but blocks initial value is 0 for signed and 1<<(width-1) for unsigned
- planned changes
    - wrapping is allowed only once cap has been reached, and rotate_left activated. 
    - phys->virt and reverse translation arithmetic changed to include a rotate_left(1) after splitting from max cap.
        - a bit more info - the right and left physical halves of the block become 2 blocks, rotate_left(1) is applied to the virt->phys translations, and the remaining elements are spread across the physical space.
        - the negatives (or upper half) i think map to odd physical indeces, the positives (or right half) map to even spaces I THINK. 
    

- Block Primitive
    - block is generic over strategy, Block< Overprovisioned > ::new() makes an overprovisioned block. 
    - strategy determines how find slot, insert_before/after, addr_range, etc. actually work
    - adaptive will be a future strategy
    - insert_before, insert_after, get, get_mut, cursor, remove, virt->phys, phys->virt, compare(ptr,ptr)

Its a bit annoying that a block-level interface user doesnt get to use the arena at all but thats the price we pay i guess. Block needs set_prev and set_next methods that map the ordering tag modification. 
If the arena could somehow be generic over the things that impl block-like thatd be nice. 

theres 2 orderings - nodes, and values. blocks can expose an ordering over nodes. 
its up to the structure to expose an ordering over values. 
No i dont think a general arena is possible for the block level users. 
For a b+tree a vecdeque lets the root stay at 0 , everything else that splits can just go on the end idc. 

## Note 
realized a node can have children when its inserted. The root for example .
Also the same function impl'ed in different blocks can have different arg names so long as types match. 
If im taking the ordering as a generic arg i can do a little leg work for the consumer. 

bfo : we want the parent and a sibling to insert_before or insert_after. sibing is optional. 
unordered : just append we dont care
dfo : we want the parent and optionally a child

if i want to maintain an ordering automatically i need an abstract tree interface, it can do the wiring itself to maintain the ordering. 

then i just tell it the parent and the child index to insert at and its done. 

right now i need Unordered, just appends to the block to keep it easy, 
I also need Manual for no-funny-business 

# Pseudocoding
new directions 
- walker might have to be a front-and-center interface for the arena. 
- walker supplied by consumer needs lineage to be remapped before returning. 
- block level functions that do balancing only do alterations which can statelessly compute updated ptrs 
    - and return a (block_id, ptr_range, Transform)
- adaptive arena capstone , impl fixed strategies first? 
- do i need a generic tree/ordered map thing? 
- walker needs a way to seek by PTR, so PTR needs to be ord, but not the default ord - block_id needs the arena to map it to a OrderingTag, generally a u64, first gets 1<<63, append/prepend add/sub 1<<32, insert takes the mean of what its inserted between.
- are virtual pointers worth the overhead? Should i supply a way to index by physical pointer? Making no guarantees about physical ptr stability? 
    - vptrs arent stable across shifts which is the big one
    - they ARE stable across grow/spread
    - theyre currently not stable across append/prepend splits without wrapping, and doing that would complicate
        - the ptr seek/comparison. 

- on append split - left half keeps  -32768..0 , right keeps 0..32768. why bother ever splitting in half though? Just make a new node on the right. I guess if we're getting mid inserts it can be bad. I think itd mostly just be 'done' though. 

- on random split, -32768..0, etc. , yea that does hurt a bit. even if we spread things (which would work with wrapping) thats still a remap of all the pointers into the block. If we allowed ptrs to wrap on the end, maybe we adjust v_offset? actually wouldnt we just be shifting out of the address space? If we shift everything so they live at even addresses (physically in memory) spanning the whole deque, then we go from addr_shift = 0 back up to addr_shift = 1 ... funny isnt it? is my math right there?

say we had -128, we bitshift it left 1 so the sign is shifted out, then... 0b11111111 becomes b11111110
and if addr_shift goes from 0 to 1 that means the physical would be 0b01111111 so 127? the old min becomes the new max? what became the min? Nothing right? 

so if addr_shift became -1... all the vptrs would have to be doubled, overflowing, to become physical indeces. but we're unable to express the spaces in between them as virtual addresses... right? the previous positive range is still valid... could those interleave somehow? what if we rotate the bits? 
well, when the positive addresses overflow, they become negative right? Do they become odd?  
64->128=-128...

so we need a more clever spread for a wrap. we're trying to preserve all the negative ptrs, while allowing positive ptrs to interleave them. 
that to me sounds like the rightmost bit has to go into the leftmost place, and vice versa, so a rotation instead of a shift. 
so item[phys] = item[phys.rotate_right(1)]? But 0 is just 0. 

So the contract must be that the physical ordering of the nodes implies the nodes logical ordering.
Also when does the shift become a rotate? from the beginning i guess? 

Yk what i think unsigned indexes for the blockptrs would have been fine if they just started out at MAX/2 instead of 0. 

I do think this is a special case , wrapping should only be allowed when cap>=PTR::max-ptr::min. 

What about when it splits again?
The pointers are already interleaved. 
Hmm well 0b01... was the evens, and physically the lower half, 0b10... were the odds, the were the upper half (unsigned ptrs). 
The new min lies in the middle, and the end at mid-1. for signed ints 0=start, -1=end. 
For the left half -128..0 or 128..256 for unsigned ( i think) all the negatives -64..0 end up at positive indeces 2*abs(i). in signed arithmetic thats just doubling the distance from min, in unsigned its a bit rotation. simpler probably. 
I dont see a reason why a full block can't keep splitting with rotation. but the wrap point seems different. 
Their starting points dont move, thats it. so the left half's min is still at phys 0 while the right half's min is still at MAX/2. 

So the right half needs that offset to happen so it can act like an ordinary shift. 
If we make sure the right half gets moved to the physical address 0 first before we spread it, the ptrs are stable just by a change of voffset. 
voffset becomes a wrapping add of MAX/2. 
So we go from virt<< shift + offset (signed)
to (virt+offset).shift_right(shift).rotate_left(rot)

So any remapping ranges *have* to be expressed in physical addresses, otherwise they wont capture this. 

When we're comparing ptrs we have to map them to their physical addresses and compare them. 
If we have to visit the block anyway we might as well store the ordering tag on it. 

Most ranges are going to be within the same block anyway , one we're already in, so accessing that shouldn't be hard. 

Can i get the wrapping math to be consistent with non-wrapping blocks? What actually is allowed? 
I think ... basically we constrain the wrapping arithmetic to just address translation on max_cap blocks. 
Honestly once its max cap we dont need the vecdeque either, it can just be a vec. 

virt<< shift + offset is equivalent to (addr + voffset) << shift if offset >> shift = old offset. 
so before when we prepended once v_offset becomes 1 right? So vptr + 1 = 0 , regardless of the shift.
Now itd be 1<< addr_shift , and when we prepend, we increase it by that. 
addr_shift is equivalent to rotate for addresses 0..MAX/2, so do we just artificially constrain it until it hits max cap? well actually , rotate_left(0) is still fine for append/prepend. 
But for random... we dont start at MID/2 , we start at MID/4, when we do our final grow and spread, rotate_right(1)->rotate_right(0), then when split we swap to rotate_left(1) and never change after that. 

so no enum or branching, just 1 additional instruction and 1 additional field per block, set on split at max cap. 

of course none of this matters if the caller is storing (U,I) full pointers cuz we'd need to visit all those anyway. 

Lets try a simpler impl first - just random that only spreads&shifts on split or out of budget. 
We'll use overprovisioned ptrs first , so appending and prepending and address exhaustion arent a concern. just running out of cap. 

oh but how does wrapping work with overprovisioning? I think the same right? 
256,512...65536 fills a u16s addr space for a u8's cap. When we split, the addresses still overflow like we want... we just have a nonzero right shift before our rotate_left. though i think we need to do a conversion in the middle to the lesser ptr type then back up to usize. 
thankfully overp is a const gneric so the compiler should easily optimize that branch out.
virt->phys:
    if OVERP
        (virt+offset).shr(shift).as_halfptr().rotate_left(rotate)
    else 
        (virt+offset).shr(shift).rotate_left(rotate)

with the manual block impl we don't care about any of the walker stuff so we dont have to do that right now. 
block just exposes prepend, append, insert_before(PTR), insert_after(PTR)


## manual b+tree
for a btree we concern ourselves with the following :
each block is a tree in a forest. 
if U=I, block_id = block_idx, then we just query our tree for the value of its bottom node, go to that tree / block, and continue. 

we need the subtree to i guess just store the address of its root in the block. 
We need a variant of block.insert that takes a fixed position also. 
and a find slot that doesn't cross that position. 
Since the root should be the first thing inserted, itd be at virtual address 0 for signed or MAX/2 for unsigned. 
If we fix that it might make find_slot simpler...maybe maybe not. 

A block split is equivalent to a tree split. The awkward part is that the tree grows upward.
If we have a fanout of 16, once the first block fills up, it has to split into 16 pieces + 1 for the root. 
The root block is just it, alone. It gets to have a height of 1 until its children fill up. 
Depending on the order we're storing the btree inodes in a new root is more or less just a prepend. 

For bfs block.prepend(new root), block.insert_after(left_child, right_child) //left child is old root. 
for preorder block.prepend(new_root), block.insert_after(oldroot.midpoint , right_child)

i think with this forest type design, the b+tree no longer has a fixed height. 
the subtree needs to store a bool for whether its internal or not. 

we also need a leafnode arena. if its also handled manually with pluripotent/overprovisioned block then 
we only have to worry about shifts... though , it needs a wider pointer type, which wouldnt match (U,I), otherwise
we cant store enough leaves. 

for a fanout F we can have F/2 times as many leafnodes than inodes, so 1 block of leafnodes per block of inodes is out. 

F/(F+1) actually not /2. Thats the ratio of leafnodes to total nodes. 
I think leafnodes though, basically always split in 2. If we want the tree to optimize for append/prepend its a different story. The tree would have to take advantage of that to create an empty half tree on split. 
So random with lazy spread? 
Hm if the inodes did a strict append pattern, their stride is still half_ptr::MAX(). So theyve got bits to spare.
If they did a strict random pattern, theyre dense but they don't utilize the full range of the address space. 
for a u8 for example , its max cap when overprovisioned is 16. It starts out with a stride of 16. 
If it grows_and_spreads that stride halves. [0]->[0,8]->[0,4,8,12]->[0,2,4,8,12,14] -> 0..16. so 17..128 are unused.
Our leaf arena can definitely fit more than halfptr::Max nodes in it using the unused address space of the parent.

if we knew the parent was append only, we could use the low bits to encode 16 leaves per inode for a u8.
16 -> 17,18,19,20..=31 
if we knew it was random only, we could store leaves for an inode at I at I+16...I*2+16. 

interesting isnt it? So overprovisioned arenas have a child arena that can store far more items then they can. 
It eliminates the need for reverse pointers too, we can calculate the parent from the childs ptr and the parent strategy. 

Wider pointer types would waste a ton of space, the fanout16 and u8 overprovisioned case is lucky, for u16s 
we dont want to actually have 256 slots per slot in the parent. 

We need a multiple , so our leaf can have capacity Parent*M. 
We dont really get to choose the pointers we hand out, we're subservient, so when any of the parent inodes wants to have more than M leafnodes we need to grow. preferably exponentially. The terminal btree should do its best to keep that even - making sure its terminal nodes all have a similar amount of children. Like, if sibling has 2 less than me, i shift things over. that way our leaf arena keeps the lowest feasible value for M. 

question though, pluripotent / overprovisioned isnt strictly append or random; it can be a mix.
lazy shift still shifts sometimes. 
so hows that mapping look?

say our inodes are [0,4,8,12,16,20,24,28,32] . How does that map to our leaf array? What if we want 16 leaves per 
inode still? or 15 i guess. 1..4 and 33..45?

nah src_phys*M..(src_phys+1) *M
we'd be wasting a ton of space though on the first nodes in the b+tree which dont even have leaves. 
this sort of thing would be best with bfs and a physical offset. 
so 
(src_phys-first_terminal_inode) * M..(src_phys-that+1) * M
Then when we increase M we can spread the leaves out over the new space. 

Im not sure what kind of structure this is honestly. Its like a dual-block. 2 blocks of different node types who's address spaces are intertwined. We dont insert_before or insert_after in the dual, we demand a spot for a child of the thing at (parent_address). Well i guess thats still insert_before or insert_after if it already had children. 

but the insert logic is totally different. we cant arbitrarily leave our 'slice' owned by this parent, if we overfill it the entire block needs to resize, double M. we can probably get away without updating parent ptrs by spreading our addresses. evenly across the range. in all likelyhood fanout <= halfptr width so we can get away with that without readdress. 

I think its worth developing this as a specific thing then broadening it later if we can. 
we're dodging a ton of complexity and this *should* still be faster than our previous manual arenas we made for b+tree and nibble trie. 


struct BForest {
    arena : VecDeque< ForestTree > //root goes at 0
}

struct ForestTree {
    next : u32, prev : u32, id : u32
    inodes : Block< INode, u32, Strategy::Overprovision>
    leaves : Block< LNode, u32, Strategy::Leaves>
    arena_id: u32,
    root: u32,
    height: u32,
    terminal : bool,
    is_leaf : bool
}

Ok so block.find_slot(ptr, bias, budget, stride) , prepend(value), append(value)
if budget is 0 we look for adjacent spots in bias direction, no shifting allowed. 

If we dont want to implement shifting yet we can just always spread when we cant find an adjacent spot. 
Also searching only every none_stride is wasteful i think, the array wont be full before it spreads so you'll 
overlook Some slots. Thats only for random/pluripotent though. 

When the root node fills up it promotes to an inode with 2 ptrs to 2 leafnodes. 
Its starting address is 2^31. 
We're using bfo, so our leaves block gets an offset of 2^31 with a shift of fanout. 
So the 1st leaf goes at fanout/2 with vaddr 1<< fanout/2 .
or maybe its log2(fanout)? or just , fanout/2 .  
Though i suppose we grow up to fanout, if it starts at 1, then its physical address is 1. 

Come to think of it, if we're storing the offset to the first leaf node, each ptr to a leaf just has to be relative
to the start of that inode's section. could be a u8 up to fanout 255. though, the first root will grow its leaf to full size before splitting, so we're going to have M=MAX from the start more or less. 
in that case, we could consider it like an 'overprovisioned' u64, where the u64 is made by concatenating the parents ptr and its leaf ptr. 

# Review

## Block Module
Why is there a try insert at? 
ah i see its reused for before and after, but all 3 take a physical address, which a caller shouldn't know. 
Fix : before and after take virtual and map it. 

Strategy for some reason is mem::taken, then the 'handle_insertion' is given to the strategy.
The strategy then gets to run a post insert check, gets put back , and we return. 

Ah, the ai was worried about insertion triggering a strategy change (ie pluripotent). 
Thats not a concern for the block level api, the arena does that based on the NotFound variant and other things.
Fix : need to read strategy module first

## Strategy Module 
block comment at the top is a lotta yapping.
insert budget is const rn, not sure about that
    an auto consumer shouldnt care. the strategy would though.
    a block level consumer ... might? 

assert_cap_pow2(cap) is probably overhead , if its constrained to debug asserts thats fine for now. 
instead it should be verified by tests... maybe we could make a Pow2<T>(usize) that has T impl bitshift etc. 
so we can guarantee it statically.

The InsertDelta<T> type seems pretty incomplete. 
I suppose the expected 'readdress' flow is find_slot -> fail -> bounce back 'address exhaust'. 

There's not a shove variant either, for when a item is shoved from one block to another. 

Fixes : 
I think strategy exists at the wrong level. Right now block.insert -> strategy -> feedback & operations
I think block stays more primitive, just block.insert -> operate & feedback
arena.insert(self,block_id) -> read strategy from block -> operate -> feedback. 

### impl Block Strategy
Each seems to store its budget
we can set it
they handle insertion, removal, and do a post_insert_check

handle removal has a default impl 

#### handle_removal 
return early if block is fully dense, no point in shifting to stride.
if removed value was on aligned slot also no-op
first-right is allowed to be anchor it seems - wait no that returns early
right_in and left_in do a bounds check for our first values
look to see if a neighboring aligned slot is some, if so we can shift it towards the removed slot to free up 
the none. 

### Growth Strategy
each struct independently impls new_block? why not have this on growth strategy? 
all they take is cap as an arg
Fix : that

### Default handle insertion
right now none of the strategies actually do anything special they all just call this. 
It starts from the result of find_slot :: Found
if its append or prepend we do push_front or push_back
prepend is pretty underdeveloped right now, it doesnt insert None on stride like append does. 
FoundAt(phys) currently doesn't do any sort of shifting. it just says 'free' and gives it back. 

Fix : make it symmetrical. 

### Post insert check
currently does nothing.
Fix : i dont think this is necessary? 

### Comments
I think a lot of these are ... practically wrong/useless, some are good. 

# Interfaces

as for the block primitives
try_insert_before(idx)
try_insert_after(idx)
split_end(&mut arena, block_id, range, split_strategy) -> (block_id)
split_mid(&mut arena, block_id, range, split_strategy) -> ([block_id;3])
shift(change to addr_shift)
spread() //moves every item to phys<<1, doubles v_offset. 
remove(idx)
get(virtual)

//not sold on these 4, but something like it. 
range(pos, amt, dir) -> iter //over a rage of addresses. not reversible. 
range_mut(pos, amt, dir)
cursor() //freely positionable 
cursor_mut() //supports try_insert_before and try_insert_afer 
iter() //never yields an element twice. 
iter_mut()

Use through arena.blocks[i] exposes the raw interface, 
arena itself holds the methods for automatic handling, and stores a queue of the last say, 16 insert hints given. 

Arena meanwhile has 
insert_before(block_id, block_idx, val)
insert_after(block_id, block_idx, val)
remove(block_id, block_idx) 
get(block_id,block_idx)
iter() //supports fwd, rev
cursor() //supports seek, advance, etc.
range() //same as for block

Summary of nontrivial insert cases
- block is full
    - auto : split depending on strategy
    - manual : reject inserts
- out of addresses 
    - cause is append/prepend heavy work in random block, or prepend in append, append in prepend
    - for manual, either split the block or readdress. 
- block not found in budget
    - theres a dense region, caused by strategy misalignment
    - auto : resolves based on strategy by splitting/growing/spreading
Optimization Misses : 
- sequential block has floaters at the hot end prevent an easy append/prepend on the block
    - auto fix : shove items off into another block 
- sequential inserts in the middle of any type of block except pluripotent
    - auto fix : carefully split a pluripotent block out of the middle

Things that can go wrong : 
- couldnt find a space nearby (within budget)
    - auto : strategy dependent, assuming were not out of address space...
        - append : depending on location
            - beginning (Front) : not possible, would just be a push_front if we're not out of addresses. 
            - middle : split_mid at position, would help to know if the last few inserts were sequential or random.
                - if sequential : pluripotent block only gets a few addresses around the last insertion site. 
                - if random : pluripotent block gets half a halfptr::max addresses centered on the middle of the last insertions. 
            - end : not possible, would be a push_back if we're not out of addrsses.
        - prepend : mirror append
        - random : 
            - beginning or end : split off pluripotent block from last several elements. 
            - middle : 
                - occupancy high => 
                    - if cap < max grow & spread
                    - else split in 2
                - occupancy < 75% => look at prior inserts for pattern
                    - sequential : split off pluripotent with a few elements near last insertion
                    - random : bad luck, 
                        - if cap < max : grow & spread
                        - else : split off a random block from the dense region, spread it. 
        
        - pluripotent : budget is the entire block so it cant fail. 
            - limited address space and max size to halfptr::max
            - math guarantees we can do halfptr::max appends/prepends before we hit len=halfptr::max
            - middle inserts push elements off the end to other blocks, but appending and prepending are always legal.
            - budget has to be the whole thing so that prepends/appends at any spot can clear out floaters. 
            - we have to trigger growth on len > 3/4 cap.
                - if cap >= halfptr it grows and changes strategy
                - else grow & spread & shift down 1
            - initialized with at most 1/4 halfptr::max() elements (64 for u16). 
    - out of address space 
        - append : (hint location)
            - beginning : split off a pluripotent node from the frontmost say, 64 elements. 
            - middle (has to be near end to trigger address space) : split off pluripotent node from hint
            - end : split off empty pluripotent node from end
        - prepend (mirror append) 
        - rand : look at occupancy
            - high : split in 2
            - <75% : same as above case i guess , look at prior inserts for a pattern, (sorted or rev_sorted), 
                - if there isnt one just split off a pluripotent node near hint, give it like 128 elements.
                - if there is one try splitting off a pluripotent node with a few elements near the hint location. 
    

One alternative method for remedying 'slot not found , low density'  : density inversion, or hole punching
density inversion : 
    cant be done in place. 
    if src[0].is_some{dst.push[src[0]]}
    for i in 0..src.len-1
        if src[i+1].is_some() {dst.push(src[i])}
        if src[i].is_some() { dst.push(None) } //kinda like a spread, but sparse regions get dense.
        //growth = len - occupancy, so new len is 2*len - occupancy instead of 2 * len for spread. 
hole punch : 
//take everything up to or after idx, move it left/right by amt, leave None's where it was. 
//more of a tool for the manual block managers.


# An idea about nibble tries integration
1. itd be better to call structures that make a single block a subtree , a forest. 
2. if we preorder the nodes, 'leftmost child' descent just becomes a linear walk while prefix_len is decreasing. 
3. in a forest, inodes could store u8s and leaves could be flattened and store (block_id), pointing at 0.
4. whether a inode ptr is a pointer to a leaf or not can be indicated based on the relative positions. 
    If the nodes are preordered its impossible for them to point backwards, so ptr <= current implies leaf ptr. 
    Still need to store 'terminal'. If we're avoiding the 'leaf' ptr per node, (really stingy ngl) we could try enforcing leaf=current for terminal inodes. 
    Nah that all doesnt get us enough space, except the terminal one. A single 2 tier tree with 17 nodes could fill up a 256 slot leaf node array. 
    If they cohabitate with the inodes we get the same enum problem we have right now, but it saves a read/hop. 
    we could store 4 leaves in an fnode plus parent pointers, for 20 bytes and a branch per hop. That probably fits in an inode. 

## DOA Block_Idx type needs sign
I think i need to actually go back to signed. Otherwise when we prepend and hand back the new virtual address... whats it supposed to be? 
Even if i increase v_offset, 0 was already given out, we're not repointing it, the new one has to be -1. 
So we use signed ints , just not with wrapping. 

## NonGrowing Blocks
start at max size, no v_offset map or addr_shift on lookup, we just track those on insert to decide where to put the new item. 
better lookup performance, more aggressive memory utilization, blocks can still learn they just never resize/spread. 
repoints are still done on splits, iteration performance will be horrible for low fill random blocks. 
i could call this 'SOA' instead of 'DOA' lol.

## Find Slot
address limit is the hard wall, capacity limit is a 'push_back/push_front'. 
Our search is aligned-stride * budget..aligned+stride*budget
out min/max WOULD be 0,len , but if those are at the address limits we don't want to bother. 
0 is at the limit if v_offset==PTR::MAX + 1
len is at the limit if buf.len()-v_offset == PTR::MAX + 1
so if we set variables OVERFLOW = PTR::MAX as isize + 1 , 
our left bound of the search is the max between (aligned+budget*stride) and minimum assignable address, which is the physical address for PTR::min(). 
    since PTR::Min is a power of 2 its aligned to any none_stride thats a power of 2 with magnitude < it (any practical case).
    its only assignable if v_offset < -(PTR::min() as isize)
    -V_offset
ugh this is ugly. 
just precheck these in the append / prepend cases, have them fail if that address space is exhausted. 
our rightbound is the min of aligned+budget*stride and 
im thinking for simplicity and correctness's sake, the block uses isize/usize but enforces that the PTRs it hands out are representable as PTR. 

search outward from align(position)+1 both left and right stepping by stride up to budget times
if left or right hits the end of the address space , it returns none
if right hits the end it returns append
if left hits the front it returns prepend
if left or right finds a None , it returns the position of the none

with less branches : 
max = min(align(PTR::MAX-stride)+1 , aligned.saturating_add(budget*stride))
min = max(align(PTR::MIN+stride)+1+v_offset, aligned.saturating_sub(budget*stride))
let left = min..aligned.iter().rev()
let right = aligned..max.iter.rev()
let longer = left.len > right.len {left} else {right}
//eh, lots of setup for a couple searches. lets just go one at a time. 
//and check the result after. 

right = aligned+1..align(PTR::max).step_by(stride).take(budget)
r_res = right.position(|i| buf[i].is_none())
left =  ..aligned.step_by(stride).rev().take(budget)
if v_offset == PTR::MAX + 1, {left.skip(1)}; 


# Lookup math
Going to just use a vecdeque instead of a circular array but i need to nail down the math to preserve addresses. 
Currently push_front makes the new item 0 and everything after it goes up by 1.
I need to store the number of negative elements i guess and offset the virtual address by that amount. 
so if i push front 3 times, virt_offset is 3 , and the expected virtual address is -3? 

How does address overflow/underflow work? 
Say i never prepend, append up to i16::max, len overflows i16 to -32768, offset is 0, but the direct byte representation is legal as a usize isnt it? 
But with a virtual offset if i DO prepend now, it becomes ambiguous? Furthermore iteration breaks doesnt it? 
Alright thats fine i guess. 
No pushing past ptr::max(), it requires a repoint. 
Lets call that address wrapping. 
Our repoint in this case would be just moving virtual_offset to some big negative number, then telling all the ptrs to add that, so the address space 0-32767 -> -32768->0
or the reverse if prepend is the concern. 
Maybe we just use u16s instead and start with offset 32768 -> 0? 
Different strategy configs can use a different virtual offset - append could be 256, prepend could be 65380, random could be 32768.  

What about when we add a negative number that isnt a prepend? 
If its a move its a move, we tell the arena owner some items were moved. 

So our lookup stays as lookup(virtual) -> buf[(virtual - v_offset)>>addr_shift]


# More ideas
if the 0th position represents a root then its fine to store something there, because no other nodes can point to it. 
thats an optional optimization that can be provided

it also occurs to me, insert can return an enum

InsertDelta {
    Moved (new, amount, dir),                   //increment or decrement following/preceeding amount PTRs.
    BShiftLeft (amount),            //rare case when bias changes Sequential -> Random . applies to whole block.
    BShiftRight (amount),           //rare case when bias changes Random -> Sequential . applies to whole block. 
    BlockSplit (left_block_id, last, right_block_id) //with circular arrays a repoint per arena PTR isnt necessary, only per block ptr. end stays left, everything after goes right.  
}

it also occurs to me, if the things in a block point to eachother (common case), if the arena is provided a function to get a &mut[PTR] to the internal PTRs of whatever is stored there, it can handle readdresses
and shifts internally. 

Also a clever tree structure could store 1 block pointer per subtree and limit the subtrees size so it always fits in 1 block. That way when a block splits instead of having to update
block_size ptrs it only updates 1. 

Actually nah , thatd require a bonafide circular array instead of my 2 vec solution. [0,2,4,6] -> [0,2] , ![4,6] .
The right block either leaves half of itself empty or repoints. 
Honestly thats a pretty strong motivator for a sort of circular array - no repoint on block split. 
It doesnt even need to be a 'real' circular array, we just need a start virtual address offset. For the example above the right buf's would be 4.

So address translation becomes (virt + virt_offset) >> addr_shift
If we do that, we can actually recenter our data when we spread, so it takes up equal space in rev and fwd arrays. 

there'll be a neat trick with the offsets in sequential heavy workloads - if rev or array are untouched , instead of splitting we can just swap the vecs and offset by -last. 

also, to ease the 'whole block readress' ing , i can provide functions that take an extractor that yields PTRs to elements within the block and apply the bitshift internally. 
Alternatively, i can provide a 'block_iter' that just iterates over the contents of a block, and the consumer can apply the shift. 

Double alternatively, blocks always stick to the strategy theyre born with but they dont inherit them from their parent - 
their parent decides what their strategy will be based on the behavior that creates them. 

No, i dont think i can get away from it. Datastructures utilizing the arena should be careful about how they handle cross block references.
If there's parent pointers, each thing in the arena needs to fixup each of its children, and we can follow the pointers to fixup this blocks item's parents.
If the datastructure puts no bounds and stores (block_idx, arena_idx) whole in its items, worst case scenario we have to scan the whole arena and fixup everything that points at this block idx. 

Actually its worse, when a random-block splits out a append-block, it'll also need to do a bitshift on the parents, if it shifts elements into the append block.
As a last alternative, we just leave the address-exhausted mini block as a stub.  
Or maybe we don't even wait for a realloc. If we try inserting at the end and cant find space in our budget, we immediately make a child block and put it there. Same for prepend. 
also whats our budget? ptr_width spaces separated by 2s? 

## Utility Functions
remap_internal //update block-internal pointers , requires extractor
update_parents //requires parent pointers or a means of deriving the parent from a node
update_children //updates parent pointers of children in arena

hey if the 'root' always lives at 0, and that position can be referenced from outside the block, it wont be affected by shifts so thats free. 
neat. 
makes me wanna get rid of the nonzero ptr thing. 

so basically if you guarantee the only inbound pointer to a block is to its 0th element, you get the invariant that insertions to this block won't affect any other existing blocks. 


Ok so recap : 
Blocks have utility functions for making remapping pointers easy
0 ptr is valid, and should be used (makes strategy switch cheap)
the data handed back by insert has been decided
blocks are going to store a start offset 
maybe the consumer should have a way to manually split a block? 
Actually i guess rather than 0 never moving its whatevers at block.virtual_offset. Have to persist that across shift changes. 
    for example, if idx 128..256 is split out with 128 as a new root for a new block, we dont want to repoint all of them, so the new block has virtual_offset -128 even though its physical position is 0.
    whatever pointed at it now points at block_x, 128. I think that means we can't move it or shift it over either. Or when we do, do we shift virtual offset? No that ruins everything else besides root. 
    I think when we insert our cursor just has to refuse to cross 0 when looking for open spaces. 
    Or maybe thats yet another insert function, or a flag, whether its ok to move the root or not. 
    Because thats desireable for a linked list - itd just wants to point at the minimum element. 
Trees stored with preorder can be split out simply with a range. 
So the interface might look like arena.blocks.split(new_root (vaddr)) 
So should blocks not split automatically but instead return an error on fail to alloc? 
Or maybe we just have arena.insert, block.insert, block.try_insert. Consumers that want granularity can have it. 
Try insert doesn't split, it returns an err if theres not enough space, whereas insert does it automatically. 

## Ways this might be used 

Nodes store (block_id, arena_idx)
    - doesnt care about block boundaries, just inserts. 
    - readdressing *expensive* , probably prefer to avoid it and just have stub blocks, unless there's parent pointers. 
        - even so , they lose the invariant that changes to one block don't affect others.
Only roots store block_id, descendants store only arena_idx and borrow block_id from ancestor
    - wants to control block splitting , 
    - readdressing requires an extractor but not too expensive, 
    - may use parent pointers - if they do, moving becomes something that can be done with extractors and utilities

## Pseudocode

Arena
read
insert
iter
blocks

Block
insert -> Enum(Moved,Readdressed,Split)
get -> &T
get_mut -> &mut T 
remove
try_insert //dont autosplit  
try_insert__fixed_root
force_split( at )

//block utilities

## Readdressing strategies
- random -> append
    - pack everything left, set addr_shift to 0
    - make a new block to the right with append strategy (this one becomes a stub but no readdress necessary)
    - move the few elements on the left right (moving as few as 7 elements frees up 7/8 of the space).
        - still, altering addr_shift means we either repoint or we move the items. 
        - also it doesnt help for the strategy unless we move virtual_address , which requires a repoint anyway.
- append -> random
    - no way around it, need a repoint to everything pointing to items in this block because we're going to massively increase addr-shift. 
    - perhaps append should, once in a while, insert a None at the end just so if we do hit 1 random insert its unlikely to cause a strategy shift. 
    - we can even store the none stride as 16 so its quick to find an open slot for insertion, since theyll be 16 aligned if theyre not taken. 
    - in the case where that doesnt work we can increase addr_shift by 1 and spread as we double cap. Repoint + spread, very expensive. 

I want to try to have blocks grow to their max size, or at least half of it. 
I think append blocks should start at 0, and when they exhaust address space, rollover into reverse. 
To avoid the reallocating and copying, itll immediately resize rev to its max addressable size. 

I think rationally it also depends on the size of the current block- maybe at some point its 'too expensive' to repoint.
So when block is small - readdr, change strategies
When block is large - just make a new one (random->sequential only). Or maybe 
in the append case we can split it in 2 and spread both. Biig repoint but the left half will avoid it in the future. 

if a consumer wants to never repoint , we just eat the n^2 insertion and make a new block when we run out of address space. 
This feels like a try_insert thing - basically if its 'free' do it, if it requires a move, split, or readdress, thats a different return type, and the action is not committed.

so then, insert has a bunch of fucking variants that give the user control over various facets of how it works. bleh. 
all this is handled easily internally with parent->child ptrs and extractors but thats overhead. 

Maybe for readdress we just say 'this block changed strategies , heres a function that maps ptrs to items in it to their new value'. 
It presumes the ability to iterate over things that point into this block in order so hopefully thats cheap but its the consumers problem. 
If they only point to root then the function will do nothing.

Insert default behavior : 
    move, shift, alter strategy, dont move root of block
    tell the caller afterward what was done and the address of the inserted thing
insert< const move_root = false > 
    maybe i can use const generics to parameterize the behavior of insert
try_insert
    don't allow moves, shifts, anything, if there would be side effects we err.
    If its free, insert and return Ok(place)

Other strategy : pluripotent.
addr_shift + log2(cap) = ptr_width/2 . 
So for a u8 with cap 4, wed be 0,4,8,12 , then 0,2,4,6,8,10.... 
Basically, we wont run out of address space until we have ~1-2*sqrt(MAX) elements. At that point, based on the number of appends/prepends we got, we decide what strategy to adopt. 
Another neat thing - this captures the overprovisioned pointer case. a i32 will be able to stay pluripotent and maintain good insert for random and sequential without ever triggering readdress. 
It just needs to adjust addr_shift when it spreads. 

lets try and nail down these biases. 

Append : 
repurpose rev as 2nd half once fwd fills (use virt_offset)
insert 1 None every ~ slots
addr_shift is 0

Prepend : 
When rev fills, first points to the end of the fwd array, prepend moves it back. 

actually both of these are the same, we just have a first and last, then use wrapping add when we append/prepend. 

recap ; 
pluripotent strategy type
insert is generic over some const params (moveable root)
try_insert only inserts if its trivial, otherwise returns an Err Enum with the necessary operation before doing anything.
block exposes 'split' 
    still dont know what that looks like
block has helpers for repointing that use callbacks on the items to get pointers

plan : 
complete circular double ended array
write functions that perform shift/pack
write insert strategy functions (sequential, random, pluripotent)
    actually, i think these are just different initializations, the options and parameters are the same. 
Actually in random, we could potentially save the 'addr_shift' change until we actually run out of internal storage, and insert a None on every other end hit when appending.
That lets us reuse the 'none stride' that append/prepend would have. 
Ok this is seeming less insane!


# Refinement v3

Sparse/Dense/Packed, Technically its Dense not sparse or continuous

insert takes a position and attempts to insert an element such that the ordering would be preserved if it were inserted at that position.
Insert(hint) -> iter< item=ptr > { left_end, left_start, right_end, right_start, current }

Adaptive Structure - blocks are initially optimized for random insert, but repeated append/prepend shift layout and addressing to favor it.
Logical addressing - Initially address space is utilized fully - for u8 with cap of 16, our stride is 256>>4. 
When capacity increases, stride decreases so that we can utilize addresses between the previous ones. 
maybe address scale is a better term? 

Block< PTR > { 
    capacity : PTR,
    addr_shift : u8
    ...
}

block.new() {
    capacity = 1;
    addr_shift = PTR::width() ;
}

block.grow( append : bool) {
    capacity <<= 1;
    if (append) {
        addr_shift >> (addr_shift.trailing_zeroes() >> 1)
        //every pointer now needs remapping. 
        //address space linearizes in 4-5 steps instead of 16. 
    }
    else {
        addr_shift >>= 1;
    }
}

block.phys_address(logical : ptr) -> ptr {
    let phys = logical >> addr_shift
}

block.logical_address(phys : ptr) -> ptr {
    logical = phys << addr_shift
}

so assuming we spread : 
cap = 1, shift=8 (u8)
addresses [0->0]
cap = 2, shift=7
[0->0, 1->255]
cap = 4, shift=6
[0,64,128,196]
cap=8, shift=5
[0,32,64,128,160,192,224]

so the relation log2(cap)+shift=ptr_with is preserved. 

if log_cap+shift > ptrwidth
cap = 4, shift = 8
[0,256,512,768]
we overrun our address space

if log_cap + shift < ptr_width
cap = 4, shift = 0
[0,1,2,3]
we run out of physical space first

when shift changes, things need to move. 
0. When it grows, thats smooshing elements to the left, possibly colliding them. Its possible but it requires a mass repoint, unless we can guarantee there were no collisions.
    - when can we guarantee that? in the cap=4 shift=6 case, if cap stays 4 but shift=>7, we'd have to guarantee that 64 and 196 were empty...
    - maybe when len< cap/2 , we do a 'preemptive repoint' and move things off odd even indeces? 
    - the iter we give back needs to yield None for ptrs that werent moved, or Some for the new placement, and scans over the entire block. 
    - then we can shrink shift and condense (phys = phys/2). 
1. When it shrinks as cap grows, the elements can be spread across the new cap (phys=old_phys*2)
    - we can repoint requiring a repoint ST ptr=ptr>>(shift_delta)
    - if we have extra address space, we can do nothing. 
2. If it doesnt change but cap grows, we don't need to do anything. 
3. If it shrinks more than cap grows, the ptrs need to be shifted by the excess. 

So what precisely is the invariant we're maintaining ? virt=>phys remains the same? 
So when shift increases either the element moves or the pointer does... but that doesnt capture the condition where we do nothing because we have overprovisioned address space.
- virt=>arr[phys] remains the same, 
- max_block_size >= cap
- log2(cap) + shift = ptr_width  //optimal for random insertion, not a hard rule
- log2(cap) + shift <= ptr_width //if its too big, we can't address cap. but its fine if its smaller, optimal for appending. 
- log2(max_cap) < ptr_width //unable to address max_block size. 

So say in 3's case, we had a balanced cap4 array (shift=6 for u8), and we increased cap, but halve'd shift. 
196 used to point to the last (phys=3) element, if wed decreased shift by 1 instead it'd be the second to last, but now with it being 3, 
3<<3=24. 
The old indeces were
[0,64,128,196]
Our arrays new space is  
[0,8,16,24,32,40,48,56] . 
Shift decreased by 3 so all the ptrs <<3 .

I see so the spread compensates, instead of having to repoint we just double the physical index instead, thats why the math works out. 

If we overprovision our pointer, or arbitrarily limit the max size of a block to a smaller ptr's max value, we can potentially dodge having to repoint when we're out of address space. 
Say we limit the blocks size to u8::max() but use a u16 ptr, we can start with shift=8 and still append freely, just not increasing shift when we append and our block indeces will be [0,256,512,...u16::max()-255]

## Triggering Adaptive Shift

Lets just have block track the number of appends since realloc. 
If its > current_cap/2 , realloc/block split will favor an append heavy workload. 
Lets also set a general policy that blocks always fill up to block_max_size. 
We can have different initializers for a new arena that start with a block biased one way or another. 
Blocks inherit their parents bias. 
We can adapt towards a random insert strategy if appends are rare and log2(cap) + shift < ptr_width-1 . 
in that case, we know we can increase addr_shift by at least 1. 
For example, [0,2,4,6] -> [0,4,8,12,16,20,24,28] as shift 1=>2 cap 4=>8. 
This requires a repoint where new_ptr = old_ptr << delta_shift. 

# Refinement (v2)
Semicircular Array
Similar to a circular array but with the bound that begin <= 0 and end >= 0. 
Capacity originally uninit, begin/end point indicate range of initialized memory. 
Lookup : signed int -> unsigned int -> address (dont have to re-calculate signed form unsigned for iteration)
Generic over max capacity, capacity doubles when abs(begin) + end >= cap. 
Sparse by design, first and last point to terminal non-none elements. 
Supports append,prepend,insert.
Indices not necessarily sequential. 

Actually would it be simpler to have 2 vecs ? A fwd and reverse , one for positive ints one for negative, prepending is just pushing to rev?

Various methods for doubling capacity. 
- realloc 

## Insert semantics
Maybe 'insert' can default to 'insert before' , but insert(len) is valid. 
We scan left by stride from the given position, then push the elements back a space once we've found one, update ptrs and return the located spot.
The crux of this insert business is updating the pointing structure with the new addresses, as well as the address of the newly inserted element. 
If we return some mapping , the new element has to be placed first, so itd be (ptr, &[(ptr,ptr)]). 
If we instead take a cursor in, we do the modifications internally. 
Aaallternatively, we could return an iterator over the altered pointers... i like that. All we need is start,diection,amount. 
Of course, we don't know the old ones, so the pointing structure also has to be ordered. 

anyway, push, insert(hint) 
insert's hint can be an existing ptr, or ptr +- 1. 
If buf[ptr] is some, the new element will take its spot. 
shifted elements go in the direction specified by the returned iterator... nah they cant. 
They have to go right. That makes the iterator tricky if its reverse. 
What if, insert always returns 2 ptrs + the iter - new thing, old thing, other things. 
The ordering could still be wrong though, insert at pos implies new< old, so it has to go right. 
Say the closest open spot is 10 spots left though, to fit the new one in 9 elements move left to make a spot the space before PTR, we use it, old doesnt move. 
So we don't have the invariant 'new thing takes old things spot'. So we dont need to return old thing, everything around shifts in the same direction. 

so insert(hint) -> ptr,iter< ptr>. the new location may be hint, it may not be. 

Actually then if i return an cursor< ptr> just at the new items location with direction and amount, that should be sufficient. 
That means insert can only do shifts though , it cant spread. 
A complete interface would always need to return 2 iters, or rather, a proper double ended iterator that advances the front and back separately. 


## Layout Strategies
How we use our address space and how we distribute items depend on how a block is populated. 
If we populate it by pushing, we never spread, we only realloc. So when insert triggers realloc, it needs to check how. 
I can have trees inherit the stride of their parent... address stride and null stride? 
When we trigger a realloc, if it was from append/prepend we increase null stride and decrease address stride. 
Do the opposite if it was from a insert in the middle of a block that couldnt find space quickly enough. 

null stride - when we spread we put 1 None element every 'null stride'. MIGHT NOT USE THAT THO
address stride - might be a better approach.  physical address = cap / (address_stride).
when cap doubles, physical address doubles, unless address stride also doubles. 
So when we want to leave the new memory available for append/prepend, we don't also increase address stride. 
Otherwise if we're spreading and reallocating, we DO want to leave gaps in the physical memory, so we spread the items out without
having to update pointers. 
Say our initial 'max addr' is 256. 
If we ever update it, we have to repoint everything in the block. 
Thats an option if we run out of address space and our block is still small.

For a block with 4 entries, the indexes would be 0,64,128,196 - that leaves us 64 appends before a u8 runs out of address space. 
starting from 2 itd be 0,128 . And 1 will always be an append/prepend, so i don't think we spend address space in that case. 

So basically, when we add to an extremity we modify cap and address_space (like that name better) in tandem, when we fill in the middle
we move elements but don't modify address space, only cap.
If we try to append and cap is at its limit but address_space isnt, 

Actually if we halve address stride without increasing cap, we have to repoint but we free up half our address space. 
Say our pointer is a u16, but we start with an address space of 255. 
As we append we dont increase address space, but cap does increase, so our actual indexes go to 512, 1024, 2048 up till we hit u16::max at 256 elements. 
At that point, we don't need to just realloc, we need to repoint also to shrink address stride. 
However up till that point, we didnt have to shift, spread, or repoint. 

Say on the other hand, we spread each time due to middle insertions filling up the array. 
We haven't needed to repoint though, until again, we run out of address space at N=255. 
If we dont use address strides lookups a bit faster, but every spread also repoints, however append/prepend never repoint. 

Its probably sensible to have address stride start at its max value, but adapt quickly if we get lots of appends/prepends. 
Better to repoint and get to a stride of 1 when theres few elements in the block. 
So, address-space starts at ptr::max but from each append/prepend past a size of say, 16, we square root it and repoint. 
If we happen to run out of address space down the line, we can always repoint.
Man my naming is terrible but im sleepy. 

We should also re-increase it aggressively from middle inserts. Append/prepend heavy workloads should only get optimized for if theyre 99% of the load.

come to think of it, btree balancing can also take advantage of that. 
For example, if we know our keys will be strictly increasing, (actually a sorted vec would make the most sense) , but anyway a btree could leave the right/left half empty when it splits and raises its root node. 
You could even do it on a per-node level and let rebalancing handle the 'edge case' of a middle insertion. 




# sparse ordered arena

- double ended, store 2 vecs, negative indexes get inverted to usizes and go into rev
- max size, indexable by PTR const generic. 
- 0 is invalid, so consumers can use Option< Nonzero < PTR >> to point into the arena
- realloc threshold, target_density
- when we insert and run out of space at one end, create a new vector, insert into it. 
    - maybe we have a 'tail' vec for both fwd and reverse. 
    - i think the problem is that our realloc/spreading is controlled by a single insertion, we're not balancing that out
    - how about we trigger spreading when we traverse some trigger number of elements and cant find a space? 
        - also, inserting at the beginning or end first tries shifting a start/end ptr. 


# BLOCKS
the arena is a Vec< Block > 
a ptr into the arena takes the top half as block_idx and the lower half as item_idx - halfptrs
blocks store { Vec< buf > , first, last, beginning, end }
A blocks max capacity is halfptr::max 
a block gets its full address range, but signed (sorta) - -32756 to 32756 including zero. 
we only use negatives when prepending, to avoid having to shift pointers of subsequent elements. 
we may have to realloc when we run out of address space - but even so, the memory won't be wasted, because the block won't grow in that case, we just make a new block. 

so append : increase end (unless we run into L or beginning), use new space
prepend : decrease beginning (unless we run into O or end), use new space.
insert : start from a position, skip by (free stride) looking for a vacancy, both forward and backward.
(disperse put vacancies on odd elements, no point in checking even ones). 

when we grow, block size always doubles, as do begin and end. first and last point to elements, not memory bounds.
spread can happen without growing, if the 'usable space' can double by moving begin and end instead of reallocing. 
spread is triggered when we attempt to insert but find no usable space within some amount of spaces, determined by the current len/capacity of the block.
grow is triggered when first and last need to be moved but overlap - spread can trigger this by attempting to double both, but append and prepend also trigger it by trying to move them directly.

we can possibly make the 'spread' adaptive, based on how often its triggered from an insertion vs how often a block triggers realloc from append/prepend. 
have a block store 'stride' . by default its 1, the minimum it can take. Make the max say, 16. when we realloc, if it was triggered by append/prepend, increase stride by 1. 
If it was triggered by a middle insertion, decrease stride by 1.
When we spread, we insert 1 None element every 'stride' . 
That way if we have a block thats completely dense because it was made entirely by append/prepend, we're not going to fill it with Nones that will never get used just because 1 insertion happened in the middle. 
It stays at 15/16 density, which is quite good. 
To be clear, the capacity still doubles when it grows, no matter what. 

Our Arena actually needs a Vec< (prev, Block, next) >, so we don't trigger cascading shifts when we need a new block. Thatd be horrible. 
The linked list is only needed when we're iterating across blocks, ptrs to a block still use its index in the arena. 

# insertion
ok, these need to go in order BUT we cant assume Item is ord. 
Our leaf nodes arent ord, for example, we cant compare them to find out where to put the item, the caller has to request a space. 
They also need to provide a iter_mut< Item = &mut PTR > double ended iterator to the pointing datastructure so we can update ptrs we shift. 
On insert we check if len=0, if so we just push, dont bother with the cursor and return. 
otherwise , we call next() on the iter to get the position we're going to be inserting before. 
I think maybe looking 'outward' first is the best approach? That way its symmetric and we have a better shot of expanding the usable space of the array. 

The cursor provided to us needs to yield a cursor of the same ptr... or we need distinct insertion methods.
Say something in the arena is pointed to by multiple things, to keep those up to date we need to update all of them, so 2 level iter. 
But if the structure guarantees that each item is only pointed to by at most 1 thing, we dont need a 2 level iter.

## Splitting
should blocks overflow into neighbors? 
When do we make a new block? 
I don't think we spread it, unless the split was triggered by a spread? 
So we make a new block, repoint half of the PTRs, copy over the items (on prepend, first half, on append, second half, on spread, second half but also spread both) to a new block, wire it into the linked list.
I think blocks *do not* overflow into neighbors. I don't think theres any benefit. New blocks arent made till the previous one was unable to split further. 
If it was made by append/prepending, itll be very dense and can basically be at a nice point where cap~=len, and it likely wont have to be inserted into anymore.
If it was made by random insertion, leave its space for it to fill. 


## Pointer Exhaustion
Im thinking instead of doing jank stuff like splitting a u32 into a u16 and a i16, we just have our PTR be (u16,i16).
The block vec use a linked list so u16 is fine , we can prepend without signed ints, but internally we want to be able to prepend in a block so we need i16.
Say we've exclusively appended into a block - itll be full from 0..2^15-1. We can't point to a higher address with an i16, so we need to split it, even if our max_size was u16::max. 
SO, if we set our max block size to i16::max, we need to worry about where we put begin and end in the new blocks after splitting - in append heavy work, it makes sense to put begin near i16::min, 
and the reverse for prepend heavy work. If neither, we try and balance it so begin = -end. 
We can tell if our work is 'append heavy' or prepend heavy by the value of stride, or the discrepancy of begin and end. 
In a block thats seen lots of appending the absolute value of end >> abs (begin), and stride will be high (anything above 3 tbh). 

## iteration
don't do a mod at each index, just do 1 or 2 loops 
we need start and end as their usize counterparts so 
let ustart = if start > 0 {start} else {len+start}
let uend = if end > 0 {end} else {len+end}
if start > end
    start..len , 0..end
else 
    start..end
curious though, given len is a power of 2, is mod cheap? 
is start>0{start}else{len+start} equivalent to start%len ? 

other than that we just iterate over the blocks, then the items in each block, till we hit block.next==None or block.prev==None, and we return None.

A tricky bit though - say we store our b+tree nodes in 1 arena, then leaves in another arena, and keys in a third.
For now i think we need a no-aliasing policy- each item in the arena can only be pointed to by one thing. 
In the nibble trie, leaf nodes and inodes abide that policy, its just keys that dont - many nodes may point to a single key. 
As for the 2d iter, perhaps just an iter over &[&mut PTR] would be best.  

## Stable Indeces on Repeated Spread
Idea for stable indeces across spread/grow - divide PTR by cap

1,2,3,4,5,6,7,8
spreads to 
1,0,2,0,3,0,4,0 ...

say our ptr type is u8, our cap is 4. 
The ptrs we give out are 
0,64,128,196

64>>6 = 1.  

what we want is i/cap, where cap is a power of 2
our stride is 2^max. 
since cap is 2^2, our stride is 2^8-2, in this case. 
when its 8, 2^3, our stride halves to 2^5 (32).  

there's a downside to this - previously we iterated through the block in sorted order and made sure everything went at an even space. 
The odd spaces will remain free, but odd spaces from before that werent filled will turn into even spaces that arent filled in the new buffer. 
Maybe worth it to avoid a linear scan over the whole thing, but each lookup is 1 extra instruction, a bitshift. 

This doesnt play nice with append/prepend heavy blocks either, youd run out of address space fast. 
Maybe we only do this when stride is 1 and we're growing from spread. 
Have spread's default be 3, so it takes 2 grows by spread without an append/prepend to take over. 

Maybe we need append_grow, prepend_grow, and spread_grow or something idk. 

## circular
I think we restrict 'begin' <= 0 to make the math simpler.
phys_idx = if i < 0 {len + i} else {i}
