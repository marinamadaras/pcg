# async-blindness

Requirements: rust nightly `nightly-2026-01-22` (pinned in `rust-toolchain` at repo root), node.js.

All commands are run from **`cs4715/async-blindness/`**.

---

## Visualization

```bash
# build pcg-bin (once)
cd ../../pcg-bin && cargo build && cd -

# install visualization dependencies (once)
cd ../../visualization && npm install && cd -

# run pcg on a file with visualization enabled
REPO=$(cd ../.. && pwd)
PCG_BIN="$REPO/pcg-bin/target/debug/pcg_bin"
PCG_VISUALIZATION=true PCG_VISUALIZATION_DATA_DIR="$REPO/visualization/data" \
  "$PCG_BIN" resources/test_yield_invariant.rs

# start the visualization server
cd ../../visualization && npm run dev
# open http://localhost:8080
```

---

## Evaluation on tokio

Clone tokio next to the repo root:

```bash
git clone https://github.com/tokio-rs/tokio ../../../tokio
```

Then from `cs4715/async-blindness/`:

```bash
REPO=$(cd ../.. && pwd)
cd "$REPO/pcg-bin" && cargo build && cd -

NIGHTLY_LIB=$(rustup run nightly-2026-01-22 rustc --print sysroot)/lib
PCG_BIN="$REPO/pcg-bin/target/debug/pcg_bin"

DYLD_LIBRARY_PATH="$NIGHTLY_LIB" RUSTC="$PCG_BIN" PCG_BE_RUSTC=true \
  PCG_CHECK_YIELD=true PCG_CONTINUE_ON_PANIC=true PCG_MAX_BASIC_BLOCKS=300 \
  cargo +nightly-2026-01-22 build \
    --manifest-path ../../../tokio/Cargo.toml \
    --no-default-features --features sync \
  2>&1 | grep "PCG YIELD"
```

Expected output: lines of the form `// PCG YIELD CHECK: <fn> OK` (195 functions), with zero `VIOLATIONS` lines.

`PCG_CONTINUE_ON_PANIC=true` catches any function PCG cannot handle and skips it, so one unsupported function does not abort the entire run. Functions skipped due to a panic print `// PCG SKIPPED` (non-async) or `// PCG YIELD SKIPPED` (async).

---

## Tests

### Unit tests (yield-checks)

```bash
cd ../.. && cargo test --lib -- eval_utils && cd -
```

Tests the three yield-check predicates (`no_gain`, `appeared`, `liveness`) in isolation, including cases that prove each check actually fires.

### Yield invariant suite

```bash
REPO=$(cd ../.. && pwd)
NIGHTLY_LIB=$(rustup run nightly-2026-01-22 rustc --print sysroot)/lib
DYLD_LIBRARY_PATH="$NIGHTLY_LIB" PCG_CHECK_YIELD=true PCG_ALLOW_BORROWCK_ERRORS=true \
  "$REPO/pcg-bin/target/debug/pcg_bin" \
  resources/test_yield_invariant.rs 2>&1 | grep "PCG YIELD"
```
