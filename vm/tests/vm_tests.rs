use ast::*;
use bytecode::compiler::BytecodeCompiler;
use vm::vm::{InterpretResult, VM};

#[test]
fn test_vm_execution() {
    let mut compiler = BytecodeCompiler::new();

    // expression: print(10 + 20 * 2);
    let left = Spanned {
        node: Expr::Literal(Literal::Integer(10)),
        span: 0..0,
    };
    let right_left = Spanned {
        node: Expr::Literal(Literal::Integer(20)),
        span: 0..0,
    };
    let right_right = Spanned {
        node: Expr::Literal(Literal::Integer(2)),
        span: 0..0,
    };

    let right = Spanned {
        node: Expr::Binary(Box::new(right_left), BinaryOp::Mul, Box::new(right_right)),
        span: 0..0,
    };
    let add = Spanned {
        node: Expr::Binary(Box::new(left), BinaryOp::Add, Box::new(right)),
        span: 0..0,
    };

    let target = Spanned {
        node: Expr::Identifier("print".to_string()),
        span: 0..0,
    };
    let call = Spanned {
        node: Expr::Call(Box::new(target), vec![], vec![add]),
        span: 0..0,
    };

    compiler.compile_expr(&call).unwrap();
    let program = compiler.compile_finish();

    let mut output = String::new();
    let mut vm = VM::new(program);
    let result = vm.run(&mut output);

    assert!(matches!(result, InterpretResult::Ok));
    assert_eq!(output, "50\n");
}

fn run_viyal_vm(source: &str) -> String {
    let mut parser = parser::Parser::new(source);
    let program = parser.parse_program().expect("Parse failed");
    let mut tc = typechecker::TypeChecker::new();
    tc.check_program(&program).expect("Typecheck failed");
    let compiled = BytecodeCompiler::new()
        .compile(&program)
        .expect("Bytecode compile failed");
    let mut vm = VM::new(compiled);
    let mut output = String::new();
    let res = vm.run(&mut output);
    assert!(
        matches!(res, InterpretResult::Ok),
        "VM failed: {:?}, output: {}",
        res,
        output
    );
    output
}

#[test]
fn test_vm_primary_constructor_and_inheritance() {
    let src = r#"
        class Animal(String species) {
            String kind() {
                return species;
            }
        }
        class Dog(String name) extends Animal {
            void speak() {
                print(name);
            }
        }
        class Main {
            void run() {
                var d = new Dog("Rex");
                d.speak();
            }
        }
    "#;
    assert_eq!(run_viyal_vm(src), "Rex\n");

    let inherited_method = r#"
        class Base {
            int magic() {
                return 99;
            }
        }
        class Sub extends Base {
            int doubled() {
                return magic() + magic();
            }
        }
        class Main {
            void run() {
                var s = new Sub();
                print(s.magic());
                print(s.doubled());
            }
        }
    "#;
    assert_eq!(run_viyal_vm(inherited_method), "99\n198\n");
}

#[test]
fn test_vm_safe_access_null_coalesce_and_match_binding() {
    let src = r#"
        class Box<T>(T value) {
            T get() {
                return value;
            }
        }
        class Main {
            void run() {
                var b = new Box<int>(21);
                print(b.get());
                print(b?.value ?? 0);

                var m = match 10 {
                    0 => 1,
                    x => x + 5,
                };
                print(m);
            }
        }
    "#;
    assert_eq!(run_viyal_vm(src), "21\n21\n15\n");
}

#[test]
fn test_vm_gc_collects_unreachable_objects() {
    let compiled = BytecodeCompiler::new().compile_finish();
    let mut vm = VM::new(compiled);

    let before = vm.live_object_count();
    let _temp1 = vm.allocate(vm::object::GcObj::String("garbage_1".to_string()));
    let _temp2 = vm.allocate(vm::object::GcObj::Array(vm::object::ArrayObj {
        elements: vec![interpreter::value::Value::Integer(1)],
    }));
    assert_eq!(vm.live_object_count(), before + 2);

    let swept = vm.collect_garbage();
    assert_eq!(swept, 2);
    assert_eq!(vm.live_object_count(), before);
}

#[test]
fn test_vm_async_await_and_nested_futures() {
    let src = r#"
        async int leaf(int x) {
            return x * 2;
        }
        async int compute(int n) {
            var a = leaf(n);
            var b = await a;
            return b + 10;
        }
        class Worker(int base) {
            async int work(int delta) {
                var inner = await leaf(base + delta);
                return inner;
            }
        }
        class Main {
            void run() {
                var fut = compute(5);
                var res = await fut;
                print(res);
                // Re-awaiting a completed Future returns memoized result
                print(await fut);

                var w = new Worker(3);
                print(await w.work(4));
            }
        }
    "#;
    assert_eq!(run_viyal_vm(src), "20\n20\n14\n");
}

#[test]
fn test_vm_logical_unary_and_closures() {
    let src = r#"
        bool boom() {
            print(999);
            return true;
        }
        class Main {
            void run() {
                // Short-circuiting && and || must NOT call boom()
                var a = false && boom();
                var b = true || boom();
                print(a);
                print(b);

                // Unary ! and -
                print(!false);
                print(-7 + 10);

                // Lexical-capturing closure
                var offset = 100;
                var add_offset = fn(int x) => x + offset;
                print(add_offset(23));

                // Block-bodied closure
                var mul = fn(int x, int y) {
                    return x * y;
                };
                print(mul(6, 7));
            }
        }
    "#;
    assert_eq!(run_viyal_vm(src), "false\ntrue\ntrue\n3\n123\n42\n");
}

#[test]
fn test_vm_gc_soak_bounded_heap() {
    let src = r#"
        class Node(int v) {}
        class Main {
            void run() {
                mut i = 0;
                mut acc = 0;
                while (i < 3000) {
                    var n = new Node(i);
                    var arr = [i, i + 1];
                    var f = fn(int x) => x + n.v;
                    acc = acc + f(arr[0]);
                    i = i + 1;
                }
                print(acc);
            }
        }
    "#;
    let mut parser = parser::Parser::new(src);
    let program = parser.parse_program().expect("Parse failed");
    let mut tc = typechecker::TypeChecker::new();
    tc.check_program(&program).expect("Typecheck failed");
    let compiled = BytecodeCompiler::new().compile(&program).unwrap();
    let mut vm = VM::new(compiled);
    let mut output = String::new();
    let res = vm.run(&mut output);
    assert!(matches!(res, InterpretResult::Ok), "Soak failed: {:?}", res);
    // 3000 * 3 objects allocated (9000+); automatic GC must keep live heap small
    assert!(
        vm.live_object_count() < 1500,
        "Expected bounded GC heap, got {} live objects",
        vm.live_object_count()
    );
    assert_eq!(output, "8997000\n");
}

#[test]
fn test_vm_max_heap_limit_triggers_clean_error() {
    let src = r#"
        class Node(int v) {}
        class Main {
            void run() {
                var a = new Node(1);
                var b = new Node(2);
                var c = new Node(3);
                var d = new Node(4);
                print(a.v + b.v + c.v + d.v);
            }
        }
    "#;
    let mut parser = parser::Parser::new(src);
    let program = parser.parse_program().expect("Parse failed");
    let mut tc = typechecker::TypeChecker::new();
    tc.check_program(&program).expect("Typecheck failed");
    let compiled = BytecodeCompiler::new().compile(&program).unwrap();
    let mut vm = VM::new(compiled);
    vm.set_max_heap(Some(2));
    let mut output = String::new();
    let res = vm.run(&mut output);
    match res {
        InterpretResult::RuntimeError(msg) => {
            assert!(
                msg.contains("Heap limit exceeded"),
                "Unexpected error: {}",
                msg
            );
        }
        other => panic!("Expected Heap limit exceeded error, got {:?}", other),
    }
}

#[test]
fn test_vm_profiling_counters() {
    let src = r#"
        int step(int x) { return x + 1; }
        void main() {
            mut i = 0;
            while (i < 5) {
                i = step(i);
            }
            print(i);
        }
    "#;
    let mut parser = parser::Parser::new(src);
    let program = parser.parse_program().expect("Parse failed");
    let mut tc = typechecker::TypeChecker::new();
    tc.check_program(&program).expect("Typecheck failed");
    let compiled = BytecodeCompiler::new().compile(&program).unwrap();
    let mut vm = VM::new(compiled);
    vm.set_profiling(true);
    let mut output = String::new();
    let res = vm.run(&mut output);
    assert!(matches!(res, InterpretResult::Ok), "Run failed: {:?}", res);
    assert_eq!(output, "5\n");
    assert_eq!(vm.call_count("step"), 5);
    assert!(vm.loop_back_edge_count() >= 5);
    let report = vm.format_profile_report();
    assert!(report.contains("step — 5 calls"));
}

#[test]
fn test_vm_top_level_global_variables() {
    let src = r#"
        var TAX_RATE = 10;
        mut counter = 1;
        int add_tax(int x) { return x + TAX_RATE; }
        void main() {
            counter = counter + 4;
            print(add_tax(100));
            print(counter);
        }
    "#;
    let mut parser = parser::Parser::new(src);
    let program = parser.parse_program().expect("Parse failed");
    let mut tc = typechecker::TypeChecker::new();
    tc.check_program(&program).expect("Typecheck failed");
    let compiled = BytecodeCompiler::new().compile(&program).unwrap();
    let mut vm = VM::new(compiled);
    let mut output = String::new();
    let res = vm.run(&mut output);
    assert!(matches!(res, InterpretResult::Ok), "Run failed: {:?}", res);
    assert_eq!(output, "110\n5\n");
}
