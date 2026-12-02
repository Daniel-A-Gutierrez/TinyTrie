# Project TODO
food for thought - 
block's interface should probably be more like a traditional allocators.
S and H both contain len , stack and heap presume individual and slice reads
maybe stack and heap should be views over block the same way allocator is, might be cleaner than one giant impl on block.

synchronization is suprisingly expensive, 10ns bare minimum for an unconstested read lock acquire.
im thinking it might be better to just put a mutex on the structure containing blocks and have that be it.

the block's allocator could use a bit of work - im not sure off the top of my head of its behavior but ideally consecutive allocs then frees shouldnt march the heap boundary, but it also shouldnt search the whole free list before growing the heap.

if i made each free-node entry hold 2 instead of just 1 'next' , and ordered them by size, that might work. so each free space becomes (len, left, right) no zeros allowed. 6 bytes but a log(n) scan instead of a O(n) scan is something. any free space under 6 bytes just gets appended to an allocation that didnt ask for it. plus if its able to aggresively utilize free slots then hopefully the number of free slots goes down so the lookup becomes faster. 

can the string handle be shrunken down? i think going for 4 bytes instead of 8 in the prefix would net us half the stack size. 

