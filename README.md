# Viyal Programming Language

**Viyal (`v0.3.3`)** is a modern, general-purpose programming language implemented in Rust. It combines Dart-like readability and static typing with a multi-backend compiler (Stack VM, Cranelift JIT, and Native AOT), first-class async/channel concurrency, predictable memory management, and a built-in developer toolchain.

> *"Dart-like simplicity with stronger systems capabilities, first-class concurrency, predictable performance, and modern developer tooling."*

- **Live Documentation:** https://solitary-flower-2058.ap-raja1234.workers.dev/docs
- **Website:** https://solitary-flower-2058.ap-raja1234.workers.dev
- **Repository:** https://github.com/bytebunkers/viyal

---

## Highlights (`v0.3.3`)

- **Clean, expressive syntax:** C-style grammar with sound static typing, type inference, generics, classes, inheritance, interfaces, top-level globals (`var`/`mut`), closures, and `match` expressions (including `{ ... }` block arms).
- **Null safety by default:** Nullable types (`T?`), safe navigation (`?.`), null coalescing (`??`), and `or { ... }` early-exit fallback blocks.
- **Multi-backend execution:**
  - **Bytecode Stack VM** with Mark-and-Sweep GC, `--max-heap`, runtime stack traces, and `--profile` execution counters.
  - **MIR & SSA Optimizer** (`SCCP`, Constant Folding, `LVN`, `GVN` with mutation invalidation, and `DCE`).
  - **Cranelift JIT** (`viyal run --jit`) and **Native AOT** (`viyal build --release`) with automatic scoped arena mark/reset reclamation for non-escaping functions.
- **First-class concurrency:** `async`/`await`, structured task runtime (`rt_async`, `concurrency`), and bounded/unbounded `channel` pipelines.
- **Broad standard library:** **22 built-in modules** covering math, strings, filesystem, OS, time, HTTP, JSON, CSV, URL, INI, paths, processes, channels, logging, collections, encoding, crypto, bitwise ops, text, statistics, validation, and raw bytes.
- **Integrated tooling:** Unified `viyal` CLI, `pub` manifest/lockfile manager, `lsp` server (diagnostics, hover, go-to-definition, dot-member autocompletion, formatting), `formatter`, `analyzer`, `debugger`, and a VS Code extension in [`editors/vscode/`](editors/vscode/).

---

## Installation

### One-line Installer (Recommended)

```powershell
# Windows (PowerShell)
irm https://solitary-flower-2058.ap-raja1234.workers.dev/install.ps1 | iex
```

```bash
# Linux / macOS
curl -fsSL https://solitary-flower-2058.ap-raja1234.workers.dev/install.sh | sh
```

### Build from Source

Requires a recent Rust toolchain (`cargo`):

```bash
git clone https://github.com/bytebunkers/viyal.git
cd viyal
cargo build --release
./target/release/viyal --version
```

### VS Code Extension

The Language Server extension (syntax highlighting, hover, go-to-definition, dot-member completion, diagnostics, and Format-on-Save) is located in [`editors/vscode/`](editors/vscode/).

---

## Quick Start

```c
import stats;
import validate;

class Account(string owner, mut int balance) {
    int deposit(int amount) {
        this.balance = this.balance + amount;
        return this.balance;
    }

    string tier() {
        return match (this.balance) {
            0..999 => "starter",
            _ => {
                if (this.balance >= 10000) {
                    return "enterprise";
                }
                return "pro";
            }
        };
    }
}

void main() {
    var acc = new Account("Ada", 500);
    acc.deposit(1200);

    var samples = [10, 20, 30, 40];
    print("Account: " + acc.owner + " (" + acc.tier() + ")");
    print("Mean: " + str(stats.mean(samples)));
    print("Valid email: " + str(validate.isEmail("ada@bytebunkers.dev")));
}
```

Run it with any execution backend:

```bash
viyal run hello.vyl                  # Bytecode VM (default)
viyal run --optimize hello.vyl       # MIR/SSA optimized VM
viyal run --jit hello.vyl            # Cranelift JIT
viyal run --profile hello.vyl        # VM with execution profile counters
viyal run --max-heap 16M hello.vyl   # Bounded GC heap limit
viyal build --release hello.vyl      # Native AOT binary
```

---

## Standard Library (22 Modules)

| Category | Modules |
| :--- | :--- |
| **Core** | `math`, `str`, `fs`, `os`, `time` |
| **Net & Data** | `http`, `json`, `csv`, `url`, `ini` |
| **System & Concurrency** | `path`, `process`, `channel`, `log` |
| **Collections, Encoding & Crypto** | `collections`, `encoding`, `crypto` |
| **Low-Level & Analytics** | `bits`, `text`, `stats`, `validate`, `bytes` |

See the full per-function documentation and runnable examples on the [Docs Reference](https://solitary-flower-2058.ap-raja1234.workers.dev/docs).

---

## CLI & Tooling Reference

| Command | Purpose |
| :--- | :--- |
| `viyal run [flags] <file.vyl>` | Run via VM, `--optimize`, `--jit`, `--max-heap`, or `--profile` |
| `viyal build [--release] <file.vyl>` | Compile to a native AOT executable |
| `viyal test` | Run project tests |
| `viyal fmt [--check\|--write]` | Format Viyal source files |
| `viyal lsp` | Start the Language Server Protocol (LSP) server |
| `viyal debug <file.vyl>` | Launch the interactive debugger |
| `viyal add <pkg>` / `viyal install` | Manage dependencies via `pub` manifests and lockfiles |
| `viyal --version` | Print the installed Viyal version |

---

## Real-World Examples

[`examples/real_world/`](examples/real_world/) contains **21 complete programs** covering OOP, closures, null safety, `match`, async/await, channels, sorting/search, rate limiting, collections, encoding, logging, and full-stack pipelines—culminating in [`21_full_platform_pipeline.vyl`](examples/real_world/21_full_platform_pipeline.vyl).

```bash
viyal run examples/real_world/21_full_platform_pipeline.vyl
```

---

## Architecture & Workspace Layout

```text
compiler/
  lexer, parser, ast          Frontend parsing and AST representation
  resolver, typechecker       Symbol resolution, generics, and static typing
  hir                         Desugaring and generic monomorphization
  mir, optimizer              MIR construction and SSA optimization passes
  bytecode, codegen, backend  Bytecode VM emitter, Cranelift JIT, Native AOT
  interpreter                 Tree-walking AST interpreter
runtime/
  gc, async, concurrency      Mark-and-sweep GC, futures, task runtime
  io, ffi                     I/O primitives and C FFI bridge
vm/                           Stack-based virtual machine & profiler
stdlib/                       22 built-in standard library modules
tools/
  cli, pub, lsp               CLI driver, package manager, LSP server
  formatter, analyzer         Code formatter and static analyzer
  debugger                    Interactive debugger
editors/vscode/               VS Code extension
examples/real_world/          21 end-to-end example programs
tests/conformance/            Language conformance test suite
website/                      Documentation & landing site
```

---

## Documentation

- **Complete Language & Stdlib Reference:** https://solitary-flower-2058.ap-raja1234.workers.dev/docs
- **Roadmap & Milestones:** [`docs/ROADMAP.md`](docs/ROADMAP.md)
- **Vision & Design Philosophy:** [`docs/VISION.md`](docs/VISION.md)
- **Release History:** See [GitHub Releases](https://github.com/bytebunkers/viyal/releases)
