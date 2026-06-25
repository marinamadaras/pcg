# PCG and Async Rust

Repository: https://github.com/marinamadaras/pcg

## Scope and motivation

Place Capability Graphs (PCG) is a model of (safe) Rust's ownership and borrowing. 
The paper reports that PCG generates a graph at every program point for 97.7% of functions in the top-500 Rust crates.
That number sounds promising, but it struck me as suspiciously high. 
The paper validates the model with mutation testing (checking that PCG rejects the same programs the compiler does), 
but there is no direct way to prove that an individual generated PCG is correct, 
so a high success rate does not by itself say the graphs are right.

I started thinking about what is interesting to model at compile time.
Concurrency is a runtime idea, not a compile-time one, so PCG cannot capture it. Async Rust, on the other hand, can be analysed at compile time. It never appears in the paper, yet it is a large part of how Rust is used.

This project explores whether PCG model async code at every program point (they don't), why it fails, and how to fix it: extending the implementation to handle async functions and the `await` construct that is fundamental to them.

---

## Approach and main results

### Finding 1: PCG is blind to async function bodies

When Rust compiles `async fn f()`, it produces two separate pieces:

1. **The outer shell**: a block that packs the arguments into a coroutine struct and returns it. It has no logic and no ownership transfers.
2. **The coroutine body** (`f::{closure#0}`): the real implementation, containing the locals (the function's variables and temporaries), the await points, and every ownership change in the function.

PCG's function-discovery loop in `pcg-bin/src/callbacks.rs` filtered on `DefKind::Fn | DefKind::AssocFn`. 
Coroutine bodies have `DefKind::Closure` and were skipped every time. So PCG analysed the trivial shell 
(`RETURN: W` plus parameter capabilities, a vacuous result) and never touched the coroutine body.

The figure below shows the PCG graph what the original implementation produces for an async function.

![PCG graph for the outer shell of an async function before the fix](pictures/async_bad.png)

This is why the 97.7% can be both correct and misleading. Every `async fn` counts as one successfully analysed body 
(the shell always succeeds), while the analysis of its coroutine body is never attempted. 
The real coverage of async logic should be counted as 0%.

**Fix:** add `DefKind::Closure` to the filter so coroutine bodies are analysed. 
This alone makes the PCG implementation panic, as it has no rule for a coroutine or closure. 
Fixing the panic means understanding how a coroutine is compiled, which the next section covers.

### Background: how is an async function compiled?

The `rustc_mir_transform::coroutine` pass ([docs](https://doc.rust-lang.org/nightly/nightly-rustc/rustc_mir_transform/coroutine/index.html)) turns every `async fn` body into an explicit state machine, a struct roughly like:

```
struct Coroutine {
    upvars...,       // variables captured from the enclosing scope
    state: u32,      // which yield point was last hit (0 = not resumed, 1 = done, ...)
    mir_locals...,   // every mir local live across at least one suspension point
}
```

This layout is what PCG was missing. A coroutine is, at the type level, 
just a struct whose fields are its captured variables (the `upvars` above), 
so the fix for the panic is to enumerate those captured variables and treat them as the value's fields, 
the same way PCG already expands a struct. In the code this addressed in `src/utils/place/mod.rs`, 
adapting it to handle the closure and coroutine cases, listing their captured variables as the fields of the coroutine struct.

At each `await`, the coroutine checks whether the awaited future is ready. 
If it is not, instead of blocking it *yields*: it suspends itself and hands control back the executor,
so other tasks can run. The locals still live at that point are saved into the struct so they survive the suspension; 
the rest are temporary and gone by then. Resuming re-enters through `Future::poll`, 
which reads `state` and jumps to the matching resume block.

A local is saved only because its value is still needed after the coroutine resumes, 
so at the yield it must still hold a readable value. 
PCG should agree: it should show that local's capability as `E` or `R`, not `W` 
(which marks a slot with no readable value, e.g. one that has been moved out).
A saved local that PCG would mark as `W` is therefore a disagreement between 
the compiler and model about what survives the suspension.

### Finding 2: the Yield rule existed but was never reached

PCG walks the MIR of coroutines, and at each suspension point it meets a `Yield` terminator (`TerminatorKind::Yield { value, resume, resume_arg, .. }`). Here `resume` is the block the coroutine continues from when resumed, and `resume_arg` is the local that receives the resumed value.

This resume behaviour was already captured by a *triple* (a pre/post capability rule for an operation) for `Yield` in `src/pcg/triple.rs`: `resume_arg` is empty (`W`) before the yield and owned (`E`) at resume. The rule had simply never been reached, since no coroutine body was ever analysed:

```rust
&Yield { resume_arg, .. } => Triple {
    pre: PlaceCondition::write(resume_arg),
    post: Some(PlaceCondition::exclusive(resume_arg, self.ctxt)),
},
```
However, this triple isn't enough to model the expected behavior of yields, as 
it covers only covers the resume slot, but nothing about the rest of the coroutine's live state across the boundary.

This comes down to how PCG restores capabilities in general. 
When a borrow expires, PCG marks the borrow as gone but _does not immediately give the borrowed-from place its capability back_;
the restoration only happens the next time the place is used. For a `yield`, the next use happens in the *resumed* body, 
after the suspension, so the snapshot PCG takes at the yield still shows the place as borrowed (`W`) 
even though its borrow has already ended.

As a concrete example, take a borrow `r = &mut data`. Once `r` goes out of scope, the borrow of `data` has ended, but PCG leaves `data` at `W`, and the snapshot at the `yield` records it that way:

```
bb10:
    StorageDead(r);          // borrow of data ends → PCG marks it gone, but data stays W
    unit = ();
    yield(move unit) → [resume: bb12, ...]   // snapshot taken here: data still shows W
```

I found this gap while trying to check properties of the yield model, for which I built an oracle (described later).

**Fix:** at each `yield`, restore `E` for the locals that show `W` but are still live at the resume point, 
using rustc's liveness as the source of truth. This is safe because the program already passed the borrow checker: 
a local whose value is read after the resume cannot still be mutably borrowed at the yield (that would be a borrow-check error), 
so its `W` must be stale. The change lives in `src/pcg/visitor/mod.rs`.

I used liveness here as a proxy for the idea that "the borrow blocking this local has expired".

---

## Evaluation setup and results

Asserting the correctness of the model is hard: there's no complete ground truth for the "right" graph. 
However, I implemented some sanity checks, which are necessary conditions any correct result 
must satisfy, and a failure points to a real bug, but passing them does not guarantee the graph is correct.

The checker (`pcg-bin/src/yield_evaluator.rs`) reads PCG's output (`PcgOutput`). 
Because nothing of the coroutine's own code runs between suspend and resume, 
at every `yield` it can compare the capability state just before the suspend against the state at the resume block entry, 
and runs three checks:
- **No-gain**: a place must not come back with *more* capability than it had.
   Excepted: the fix's `W`→`E` restoration for locals live at the resume, and the resume slot and yielded value (checked separately).
- **Moved-out**: the value moved out to produce the yielded operand must not return as `E` at the resume.
- **Liveness**: if rustc says a local's value is still needed after the resume, PCG must give it a capability that permits reading (`E` or `R`), not `W`.
A `W` would mean PCG treats the slot as having no readable value even though the code is about to read it.

The liveness check uses **rustc's own liveness analysis as ground truth**. 
rustc computes, per resume block, the locals whose values must survive the suspension. 

**Target:** [Tokio](https://github.com/tokio-rs/tokio), a popular Rust crate. 
It has many `async fn`, which makes it a good real-world evaluation reference for my implementation.

| | count |
|---|---|
| async functions analysed, all checks passed | **195** |
| async functions with yield-point violations | **0** |
| async functions skipped (PCG panicked on them) | 4 |
| non-async functions skipped | 11 |


The 4 skipped async functions hit unsupported patterns in PCG's existing analysis, 
not anything the async implementation introduced.

The figure below shows the PCG graph generated for `sync::barrier::Barrier::wait_internal`, a method from the tokio library.

![PCG graph for sync::barrier::Barrier::wait_internal after the fix](pictures/async_good.png)


Additionally, there are 2 more types of tests. The logic for the checks itself is unit-tested in `src/utils/eval_utils.rs` (11 tests).
And `resources/test_yield_invariant.rs` is a suite of 16 coroutines 
(`async move` blocks, awaits inside loops, moves and drops across a yield, references spanning a yield, nested coroutines).

---

## Limitations

**The liveness check is partly circular.** The same `MaybeLiveLocals` drives both the fix and the liveness check.

This is a consequence of using liveness as the restoration criterion. 
The property the fix actually requires is "the borrow blocking this local has expired",
and a more faithful implementation would read that off PCG's own borrow graph: restore a local iff every node blocking 
its capability is old-labelled or dead. 
That would make the fix self-contained (no external oracle) and turn the liveness check into a genuine 
cross-check of the PCG graph against rustc's liveness. 

PCG already has a mechanism for this (`pack_old_and_dead_borrow_leaves`), which removes an expired borrow from its graph and restores the borrowed-from place. But at a yield it hasn't done so by the time the snapshot is taken, so the place still reads `W`. That is why I fell back to rustc liveness, and driving the restoration from PCG's own graph instead is the natural next step.


---

## My experience
I found reading the paper very interesting, and also useful to understand the intricacies of
the ownership/borrowing rules. The explanations, together with the examples, made the 
entire topic quite accessible to me. Implementation-wise, I found it a bit more challenging,
firstly because the paper in itself did not really mention actionable limitations, and as such I had
to find ways in which the implementation might be lacking. Secondly, I had to look at
MIR to understand what rustc does under the hood with async function.


---

## References
1. Zachary Grannan, Aurel Bílý, Jonáš Fiala, Jasper Geer, Markus de Medeiros, Peter Müller, and Alexander J. Summers. 2025. Place Capability Graphs: A General-Purpose Model of Rust’s Ownership and Borrowing Guarantees. Proc. ACM Program. Lang. 9, OOPSLA2, Article 344 (October 2025), 28 pages. https://doi.org/10.1145/3763122
2. https://doc.rust-lang.org/nightly/nightly-rustc/rustc_mir_transform/coroutine/index.html