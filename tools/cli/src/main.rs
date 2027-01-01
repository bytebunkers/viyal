use notify::{EventKind, RecursiveMode, Watcher};
use std::env;
use std::fs;
use std::path::Path;
use std::process;
use std::sync::mpsc::channel;

use analyzer::analyze;
use ast::Decl;
use bytecode::compiler::BytecodeCompiler;
use bytecode::mir_compiler::MirBytecodeCompiler;
use formatter::format;
use mir::builder::MirBuilder;
use optimizer::optimize;
use parser::Parser;
use resolver::ModuleLinker;
use stdlib::register_stdlib;
use typechecker::TypeChecker;
use vm::vm::VM;

fn print_usage() {
    println!("Viyal Language CLI");
    println!("Usage:");
    println!("  viyal new <name>         - Create a new Viyal project");
    println!("  viyal run [--optimize|--jit|--max-heap <N>|--profile] [file.vyl] - Run a Viyal program or project");
    println!("  viyal test [file.vyl]     - Run tests in a Viyal program or project");
    println!("  viyal debug <file.vyl>    - Debug a Viyal program");
    println!(
        "  viyal build <file.vyl>    - Build a Viyal program to an executable (requires C compiler)"
    );
    println!("  viyal format [--write|--check] <file.vyl> - Format a Viyal program");
    println!("  viyal analyze <file.vyl>  - Run static analysis on a Viyal program");
    println!("  viyal add <pkg> <path>    - Add a path dependency to viyal.toml");
    println!("  viyal install             - Resolve dependencies and update viyal.lock");
    println!("  viyal lsp                 - Start the Language Server");
    println!("  viyal --version           - Print CLI version");
}
fn span_to_line_col(source: &str, span_start: usize) -> (usize, usize) {
    let mut line = 1;
    let mut col = 1;
    for (i, c) in source.chars().enumerate() {
        if i == span_start {
            break;
        }
        if c == '\n' {
            line += 1;
            col = 1;
        } else {
            col += 1;
        }
    }
    (line, col)
}

fn create_linker() -> ModuleLinker {
    let mut linker = ModuleLinker::new();
    if let Ok(root) = pub_tool::find_project_root() {
        if let Ok(deps) = pub_tool::resolve_dependency_map(&root) {
            for (name, path) in deps {
                linker.add_package_root(name, path);
            }
        }
    }
    linker
}

fn execute_file(
    file_path: &str,
    use_mir: bool,
    use_jit: bool,
    max_heap: Option<usize>,
    profile: bool,
) -> bool {
    let source = fs::read_to_string(file_path).unwrap_or_default();

    let mut linker = create_linker();
    let program = match linker.link(Path::new(file_path)) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("Link/Parse error at {}: {}", e.path.display(), e.message);
            return false;
        }
    };

    let mut tc = TypeChecker::new();
    if let Err(e) = tc.check_program(&program) {
        let (line, col) = span_to_line_col(&source, e.span.start);
        eprintln!(
            "Type error at {}:{}:{} - {}",
            file_path, line, col, e.message
        );
        return false;
    }

    if use_jit {
        println!("[DEBUG] Executing with Cranelift JIT");
        let mir_builder = MirBuilder::new();
        let mut mir_program = mir_builder.build(&program);
        mir_program = optimize(mir_program);
        match backend::jit::execute_jit(&mir_program) {
            Ok(res) => {
                if res != 0 {
                    println!("{}", res);
                }
                return true;
            }
            Err(e) => {
                eprintln!("JIT Execution Error: {}", e);
                return false;
            }
        }
    }

    let chunk = if use_mir {
        println!("[DEBUG] Compiling with MIR & Optimizations");
        let mir_builder = MirBuilder::new();
        let mut mir_program = mir_builder.build(&program);
        mir_program = optimize(mir_program);
        let compiler = MirBytecodeCompiler::new();
        match compiler.compile(&mir_program) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("MIR Compile error: {}", e);
                return false;
            }
        }
    } else {
        let compiler = BytecodeCompiler::new();
        match compiler.compile(&program) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("Compile error: {}", e);
                return false;
            }
        }
    };

    let mut vm = VM::new(chunk);
    vm.set_max_heap(max_heap);
    vm.set_profiling(profile);
    register_stdlib(&mut vm);

    let mut output = String::new();
    match vm.run(&mut output) {
        vm::vm::InterpretResult::Ok => {
            print!("{}", output);
            if profile {
                print!("{}", vm.format_profile_report());
            }
            true
        }
        vm::vm::InterpretResult::CompileError => {
            eprintln!("Runtime Compile Error");
            false
        }
        vm::vm::InterpretResult::RuntimeError(msg) => {
            print!("{}", output); // Flush output before crash
            eprintln!("Runtime Error: {}", msg);
            let trace = vm.format_stack_trace();
            if !trace.is_empty() {
                eprint!("{}", trace);
            }
            false
        }
        vm::vm::InterpretResult::Breakpoint => true,
    }
}

fn execute_tests(file_path: &str) -> bool {
    let source = fs::read_to_string(file_path).unwrap_or_default();

    let mut linker = create_linker();
    let program = match linker.link(Path::new(file_path)) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("Link/Parse error at {}: {}", e.path.display(), e.message);
            return false;
        }
    };

    let mut tests = Vec::new();
    for decl in program.declarations {
        match decl.node {
            Decl::Class { name, methods, .. } => {
                for method in methods {
                    if method.name.starts_with("test_") && method.params.is_empty() {
                        tests.push((Some(name.clone()), method.name.clone()));
                    }
                }
            }
            Decl::Function(func, _) => {
                if func.name.starts_with("test_") && func.params.is_empty() {
                    tests.push((None, func.name.clone()));
                }
            }
            _ => {}
        }
    }

    if tests.is_empty() {
        println!("No tests found in {}", file_path);
        return true;
    }

    println!("running {} tests", tests.len());

    let mut passed = 0;
    let mut failed = 0;

    for (class_name_opt, method_name) in tests {
        let synthetic_src = if let Some(class_name) = class_name_opt {
            print!("test {}.{} ... ", class_name, method_name);
            format!(
                "
class __TestRunner {{
    void run() {{
        var t = new {}();
        t.{}();
    }}
}}",
                class_name, method_name
            )
        } else {
            print!("test {} ... ", method_name);
            format!(
                "
class __TestRunner {{
    void run() {{
        {}();
    }}
}}",
                method_name
            )
        };

        let full_src = format!("{}\n{}", source, synthetic_src);

        let mut test_parser = Parser::new(&full_src);
        let test_program = match test_parser.parse_program() {
            Ok(p) => p,
            Err(_) => {
                println!("FAILED (Internal test parsing error)");
                failed += 1;
                continue;
            }
        };

        let mut tc = TypeChecker::new();
        if let Err(e) = tc.check_program(&test_program) {
            println!("FAILED (Type error: {})", e.message);
            failed += 1;
            continue;
        }

        let compiler = BytecodeCompiler::new();
        let chunk = match compiler.compile(&test_program) {
            Ok(c) => c,
            Err(e) => {
                println!("FAILED (Compile error: {})", e);
                failed += 1;
                continue;
            }
        };

        let mut vm = VM::new(chunk);
        register_stdlib(&mut vm);

        let mut output = String::new();
        match vm.run(&mut output) {
            vm::vm::InterpretResult::Ok => {
                println!("ok");
                passed += 1;
            }
            vm::vm::InterpretResult::RuntimeError(msg) => {
                println!("FAILED ({})", msg);
                failed += 1;
            }
            _ => {
                println!("FAILED (Unknown Error)");
                failed += 1;
            }
        }
    }

    let status = if failed == 0 { "ok" } else { "FAILED" };
    println!(
        "\ntest result: {}. {} passed; {} failed; 0 ignored;",
        status, passed, failed
    );

    failed == 0
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 2 {
        print_usage();
        process::exit(1);
    }

    let command = &args[1];

    match command.as_str() {
        "new" => {
            if args.len() < 3 {
                eprintln!("Error: Missing project name for 'new'");
                process::exit(1);
            }
            let project_name = &args[2];
            match pub_tool::init_project(project_name) {
                Ok(_) => {
                    println!("Created new Viyal project `{}`", project_name);
                }
                Err(e) => {
                    eprintln!("Error creating project: {}", e);
                    process::exit(1);
                }
            }
        }
        "run" => {
            let mut watch_mode = false;
            let mut max_heap: Option<usize> = None;
            let mut profile = false;
            let mut file_args = vec![];
            let mut i = 2;
            while i < args.len() {
                let arg = &args[i];
                if arg == "--watch" {
                    watch_mode = true;
                } else if arg == "--profile" {
                    profile = true;
                } else if arg == "--optimize" || arg == "--jit" {
                    // handled below
                } else if arg == "--max-heap" {
                    if let Some(val) = args.get(i + 1) {
                        max_heap = val.parse::<usize>().ok();
                        i += 1;
                    }
                } else if let Some(val) = arg.strip_prefix("--max-heap=") {
                    max_heap = val.parse::<usize>().ok();
                } else {
                    file_args.push(arg.clone());
                }
                i += 1;
            }

            let file_path = if file_args.len() > 0 {
                file_args[0].clone()
            } else {
                // Try to find viyal.toml and run src/main.vyl
                match pub_tool::find_project_root() {
                    Ok(root) => {
                        let manifest_path = root.join("viyal.toml");
                        let manifest =
                            pub_tool::read_manifest(&manifest_path).unwrap_or_else(|e| {
                                eprintln!("Error reading viyal.toml: {}", e);
                                process::exit(1);
                            });
                        println!(
                            "Running project `{}` v{}",
                            manifest.package.name, manifest.package.version
                        );
                        let main_file = root.join("src").join("main.vyl");
                        if !main_file.exists() {
                            eprintln!("Error: src/main.vyl not found in project.");
                            process::exit(1);
                        }
                        main_file.to_string_lossy().to_string()
                    }
                    Err(e) => {
                        eprintln!("Error: Missing file path for 'run' and not in a Viyal project.");
                        eprintln!("{}", e);
                        process::exit(1);
                    }
                }
            };

            let success = execute_file(
                &file_path,
                args.contains(&"--optimize".to_string()),
                args.contains(&"--jit".to_string()),
                max_heap,
                profile,
            );
            if !success && !watch_mode {
                process::exit(1);
            }

            if watch_mode {
                let watch_path = match pub_tool::find_project_root() {
                    Ok(root) => root,
                    Err(_) => {
                        // Just watch the parent directory of the script if not in a project
                        Path::new(&file_path)
                            .parent()
                            .unwrap_or(Path::new("."))
                            .to_path_buf()
                    }
                };

                println!("Watching for changes in {}...", watch_path.display());

                let (tx, rx) = channel();
                let mut watcher =
                    notify::recommended_watcher(tx).expect("Failed to create file watcher");

                watcher
                    .watch(&watch_path, RecursiveMode::Recursive)
                    .expect("Failed to watch path");

                for res in rx {
                    match res {
                        Ok(event) => {
                            if matches!(event.kind, EventKind::Modify(_)) {
                                // Clear terminal for a fresh output
                                print!("{esc}[2J{esc}[1;1H", esc = 27 as char);
                                println!("Change detected, reloading...");
                                execute_file(&file_path, false, false, max_heap, profile);
                                println!("Waiting for changes...");
                            }
                        }
                        Err(e) => println!("Watch error: {:?}", e),
                    }
                }
            }
        }
        "test" => {
            let file_path = if args.len() > 2 {
                args[2].clone()
            } else {
                // For MVP, look for src/main.vyl if no file provided
                match pub_tool::find_project_root() {
                    Ok(root) => {
                        let main_file = root.join("src").join("main.vyl");
                        if !main_file.exists() {
                            eprintln!("Error: src/main.vyl not found in project.");
                            process::exit(1);
                        }
                        main_file.to_string_lossy().to_string()
                    }
                    Err(e) => {
                        eprintln!(
                            "Error: Missing file path for 'test' and not in a Viyal project."
                        );
                        eprintln!("{}", e);
                        process::exit(1);
                    }
                }
            };
            let success = execute_tests(&file_path);
            if !success {
                process::exit(1);
            }
        }
        "debug" => {
            if args.len() < 3 {
                eprintln!("Error: Missing file path for 'debug'");
                process::exit(1);
            }
            let file_path = &args[2];
            let _source = fs::read_to_string(file_path).unwrap_or_default();

            let mut linker = create_linker();
            let program = match linker.link(Path::new(file_path)) {
                Ok(p) => p,
                Err(e) => {
                    eprintln!("Link error at {}: {}", e.path.display(), e.message);
                    process::exit(1);
                }
            };

            let compiler = BytecodeCompiler::new();
            let chunk = match compiler.compile(&program) {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("Compile error: {}", e);
                    process::exit(1);
                }
            };

            let mut dbg = debugger::Debugger::new(chunk);
            register_stdlib(dbg.vm_mut());
            dbg.start_repl();
        }
        "format" => {
            let mut write_in_place = false;
            let mut check_only = false;
            let mut file_path = "";
            for arg in args.iter().skip(2) {
                if arg == "--write" || arg == "-w" {
                    write_in_place = true;
                } else if arg == "--check" {
                    check_only = true;
                } else {
                    file_path = arg.as_str();
                }
            }
            if file_path.is_empty() {
                eprintln!("Error: Missing file path for 'format'");
                process::exit(1);
            }
            let source = fs::read_to_string(file_path).unwrap_or_else(|_| {
                eprintln!("Error: Could not read file {}", file_path);
                process::exit(1);
            });

            match format(&source) {
                Ok(formatted) => {
                    if check_only {
                        let norm_src = source.replace("\r\n", "\n");
                        let norm_fmt = formatted.replace("\r\n", "\n");
                        if norm_src.trim() != norm_fmt.trim() {
                            eprintln!("Needs formatting: {}", file_path);
                            process::exit(1);
                        }
                        println!("Format check passed: {}", file_path);
                    } else if write_in_place {
                        if let Err(e) = fs::write(file_path, &formatted) {
                            eprintln!("Error writing formatted file {}: {}", file_path, e);
                            process::exit(1);
                        }
                        println!("Formatted {}", file_path);
                    } else {
                        println!("{}", formatted);
                    }
                }
                Err(e) => {
                    eprintln!("Format error: {}", e);
                    process::exit(1);
                }
            }
        }
        "analyze" => {
            if args.len() < 3 {
                eprintln!("Error: Missing file path for 'analyze'");
                process::exit(1);
            }
            let file_path = &args[2];
            let source = fs::read_to_string(file_path).unwrap_or_else(|_| {
                eprintln!("Error: Could not read file {}", file_path);
                process::exit(1);
            });

            match analyze(&source) {
                Ok(warnings) => {
                    if warnings.is_empty() {
                        println!("Analysis complete: No warnings.");
                    } else {
                        for warning in warnings {
                            println!("Warning: {}", warning.message);
                        }
                    }
                }
                Err(e) => {
                    eprintln!("Analyze error: {}", e);
                    process::exit(1);
                }
            }
        }
        "build" => {
            let mut file_path = String::new();
            let mut is_release = false;
            let mut use_clang = false;

            for arg in args.iter().skip(2) {
                if arg == "--release" {
                    is_release = true;
                } else if arg == "--clang" {
                    use_clang = true;
                } else {
                    file_path = arg.clone();
                }
            }

            if file_path.is_empty() {
                eprintln!("Error: Missing file path for 'build'");
                process::exit(1);
            }
            
            let source = fs::read_to_string(&file_path).unwrap_or_default();

            let mut linker = create_linker();
            let program = match linker.link(Path::new(&file_path)) {
                Ok(p) => p,
                Err(e) => {
                    eprintln!("Link error at {}: {}", e.path.display(), e.message);
                    process::exit(1);
                }
            };

            let mut tc = TypeChecker::new();
            if let Err(e) = tc.check_program(&program) {
                let (line, col) = span_to_line_col(&source, e.span.start);
                eprintln!(
                    "Type error at {}:{}:{} - {}",
                    file_path, line, col, e.message
                );
                process::exit(1);
            }

            if is_release {
                println!("Building {} (release) via Cranelift AOT...", file_path);
                let mir_builder = MirBuilder::new();
                let mut mir_program = mir_builder.build(&program);
                mir_program = optimize(mir_program);
                let out_path = Path::new("output");
                match backend::aot::compile_aot(&mir_program, out_path) {
                    Ok(()) => {}
                    Err(e) => {
                        eprintln!("AOT Build Error: {}", e);
                        process::exit(1);
                    }
                }
                return;
            } else {
                println!("Compiling {} to native binary...", file_path);
            }

            // ── C codegen path ────────────
            match codegen::generate_c(&program) {
                Ok(c_code) => {
                    let c_file = ".viyal_out.c";
                    fs::write(c_file, &c_code).expect("Failed to write temporary C file");
                    
                    let use_clang = use_clang || args.contains(&"--clang".to_string());
                        
                        let bundled_tcc = match pub_tool::find_project_root() {
                            Ok(root) => root
                                .join("vendor")
                                .join("tcc")
                                .join("tcc.exe")
                                .to_string_lossy()
                                .to_string(),
                            Err(_) => "vendor/tcc/tcc.exe".to_string(),
                        };

                        let compilers = if use_clang {
                            vec!["clang"]
                        } else {
                            vec![bundled_tcc.as_str(), "tcc", "gcc", "clang", "cl"]
                        };
                        
                        let mut output = None;
                        let mut used_compiler = "";

                        for cc in compilers {
                            let mut cmd = process::Command::new(cc);
                            cmd.arg(c_file);
                            if use_clang {
                                cmd.arg("-O3");
                            }
                            cmd.arg("-o").arg("output.exe");
                            
                            if let Ok(res) = cmd.output() {
                                output = Some(res);
                                used_compiler = cc;
                                break;
                            }
                        }

                        match output {
                            Some(res) if res.status.success() => {
                                println!("Build successful using {}: output.exe", used_compiler);
                            }
                            Some(res) => {
                                eprintln!("C Compiler ({}) Error:", used_compiler);
                                eprintln!("{}", String::from_utf8_lossy(&res.stderr));
                                process::exit(1);
                            }
                            None => {
                                eprintln!(
                                    "Error: No C compiler found. Please install tcc, gcc, clang, or cl."
                                );
                                eprintln!(
                                    "Tip: Use `viyal build {} --release` for the dependency-free Cranelift AOT backend.",
                                    file_path
                                );
                                process::exit(1);
                            }
                        }

                        // let _ = fs::remove_file(c_file);
                    }
                    Err(e) => {
                        eprintln!("Codegen error: {}", e);
                        process::exit(1);
                    }
                }
            }
        "lsp" => {
            if let Err(e) = lsp::start_server() {
                eprintln!("LSP server error: {}", e);
                process::exit(1);
            }
        }
        "add" => {
            if args.len() < 4 {
                eprintln!("Usage: viyal add <package> <path>");
                process::exit(1);
            }
            let pkg = &args[2];
            let path = &args[3];
            match pub_tool::find_project_root() {
                Ok(root) => {
                    if let Err(e) = pub_tool::add_dependency(
                        &root,
                        pkg,
                        pub_tool::DependencySpec::Path {
                            path: path.clone(),
                        },
                    ) {
                        eprintln!("Error adding dependency: {}", e);
                        process::exit(1);
                    }
                    println!("Added dependency `{}` -> {}", pkg, path);
                }
                Err(e) => {
                    eprintln!("Error: {}", e);
                    process::exit(1);
                }
            }
        }
        "install" => match pub_tool::find_project_root() {
            Ok(root) => match pub_tool::resolve_dependencies(&root) {
                Ok(paths) => {
                    println!(
                        "Resolved {} dependencies and updated viyal.lock.",
                        paths.len()
                    );
                }
                Err(e) => {
                    eprintln!("Install error: {}", e);
                    process::exit(1);
                }
            },
            Err(e) => {
                eprintln!("Error: {}", e);
                process::exit(1);
            }
        },
        "--version" | "-V" | "version" => {
            println!("viyal {}", env!("CARGO_PKG_VERSION"));
        }
        _ => {
            eprintln!("Unknown command: {}", command);
            print_usage();
            process::exit(1);
        }
    }
}
