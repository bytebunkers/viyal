# Viyal Language Status

## Current Progress (v0.3.0 — December 2026)
Viyal's compiler pipeline, bytecode VM, native Cranelift JIT/AOT backend, async/concurrency runtime, standard library, and developer tooling are implemented and verified by the workspace test suite.

**Completed Features:**
- **Lexer & Parser:** C-style syntax with classes, generics, inheritance, interfaces, closures (`fn(...) => ...` / `fn(...) { ... }`), `async`/`await`, `match`, `for .. in`, `for .. in a..b`, `while`, `if/else`, unary (`!`, `-`), logical (`&&`, `||`), null-safe (`?.`, `??`), and error operators (`?`, `or { ... }`).
- **HIR (High-level IR):** Inline `type` alias expansion, generic class/function monomorphization, loop desugaring, short-circuit logical lowering, and null-safety lowering.
- **Static Type Checker:** 2-pass checking with mutability enforcement (`var` vs `mut`), inheritance/interface validation, generic substitution, closure typing, and `Future<T>` async/await checking.
- **Bytecode Compiler & Stack VM:** Full execution engine supporting primary constructors, inheritance method dispatch, lexical-capturing closures, async/await futures, and mark-and-sweep Garbage Collection (`runtime/gc`).
- **MIR & SSA Optimizer:** CFG builder + SSA construction, SCCP, checked constant folding, local value numbering, De-SSA, and DCE.
- **Cranelift JIT & AOT:** Native JIT (`viyal run --jit`) and standalone executable AOT (`viyal build --release`) supporting integers, floats, strings, boolean branches, bounds-checked arrays, and runtime printing.
- **Standard Library & Runtime:** `math`, `fs`, `os`, `time`, `http`, `json`, `path`, `process`, `str`, and `channel`, backed by `rt_async`, `concurrency`, `io`, and `gc`.
- **Ecosystem Tooling:** `viyal` CLI (`new`, `run`, `test`, `debug`, `build`, `format`, `analyze`, `add`, `install`, `lsp`), manifest/lockfile manager (`pub`), and LSP (`diagnostics`, `hover`, `completion`, `definition`).

## Next Production Hardening Targets
- Top-level variable declarations and string interpolation.
- Linking full stdlib (`http`, `fs`, `json`, `channel`) and closures into native AOT binaries.
- Registry hosting for `pub` packages and multi-file LSP workspace indexing.
