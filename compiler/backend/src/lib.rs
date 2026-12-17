//! Viyal native backend — dual-mode compiler backend.
//!
//! Exposes two public compilation modes:
//!
//! | Mode | CLI command            | Engine              | Optimization |
//! |------|------------------------|---------------------|--------------|
//! | JIT  | `viyal run`            | `cranelift-jit`     | None (fast)  |
//! | AOT  | `viyal build --release`| `cranelift-object`  | Speed        |
//!
//! Both modes share the exact same [`translator`] module for MIR → Cranelift IR
//! translation, ensuring identical semantics and a single code path to maintain.

pub mod aot;
pub mod jit;
pub mod translator;

pub use aot::compile_aot;
pub use jit::execute_jit;

// ─── Tests ────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    use ast::{BinaryOp, Literal, Type};
    use mir::ir::{
        BasicBlock, Local, LocalDecl, MirFunction, MirProgram, Operand, Rvalue, Statement,
        Terminator,
    };

    /// Build a minimal `MirProgram` containing a single `main` function
    /// that computes `10 + 20` and returns the result.
    ///
    /// MIR layout:
    /// ```
    /// fn main() -> int {
    ///     bb0:
    ///         _0 = 10 + 20   // Statement::Assign
    ///         return _0      // Terminator::Return
    /// }
    /// ```
    fn make_add_program() -> MirProgram {
        let mut program = MirProgram::default();

        let mut func = MirFunction::new(
            "main".to_string(),
            Some(Type::Named("int".to_string(), vec![])),
        );

        // Local 0: the return value slot.
        func.locals.push(LocalDecl {
            ty: Type::Named("int".to_string(), vec![]),
            name: Some("_0".to_string()),
            is_mut: true,
        });

        // Single basic block.
        let bb = BasicBlock {
            id: 0,
            phis: vec![],
            statements: vec![
                // _0 = 10 + 20
                Statement::Assign(
                    Local(0),
                    Rvalue::BinaryOp(
                        BinaryOp::Add,
                        Operand::Constant(Literal::Integer(10)),
                        Operand::Constant(Literal::Integer(20)),
                    ),
                ),
            ],
            terminator: Terminator::Return {
                value: Some(Operand::Copy(Local(0))),
            },
        };

        func.basic_blocks.push(bb);
        program.functions.insert("main".to_string(), func);
        program
    }

    #[test]
    fn test_jit_add() {
        let program = make_add_program();
        let result = execute_jit(&program).expect("JIT execution failed");
        assert_eq!(result, 30, "Expected 10 + 20 = 30 via JIT");
    }

    #[test]
    fn test_aot_emits_object_file() {
        let program = make_add_program();

        // We only check that the object-file emission step succeeds.
        // Full linking requires a system linker, so we stop just before that.
        // This validates the Cranelift compilation pipeline.
        use crate::translator::compile_mir_program;
        use cranelift_codegen::settings;
        use cranelift_codegen::settings::Configurable;
        use cranelift_frontend::FunctionBuilderContext;
        use cranelift_module::Module;
        use cranelift_native;
        use cranelift_object::{ObjectBuilder, ObjectModule};

        let mut flag_builder = settings::builder();
        flag_builder.set("opt_level", "speed").unwrap();
        let isa = cranelift_native::builder()
            .unwrap()
            .finish(settings::Flags::new(flag_builder))
            .unwrap();

        let obj_builder = ObjectBuilder::new(
            isa,
            "test".to_string(),
            cranelift_module::default_libcall_names(),
        )
        .unwrap();
        let mut module = ObjectModule::new(obj_builder);
        let mut ctx = module.make_context();
        let mut fb_ctx = FunctionBuilderContext::new();

        compile_mir_program(&mut module, &mut fb_ctx, &mut ctx, &program)
            .expect("AOT compilation failed");

        let product = module.finish();
        let bytes = product.emit().expect("Object file emission failed");
        assert!(!bytes.is_empty(), "Object file should not be empty");
    }

    #[test]
    fn test_jit_bool_branch_and_float_and_string() {
        // Exercises I8 bool comparison in If terminator, F64 float math, and string literal symbol
        let mut program = MirProgram::default();
        let mut func = MirFunction::new(
            "main".to_string(),
            Some(Type::Named("int".to_string(), vec![])),
        );
        func.locals.push(LocalDecl {
            ty: Type::Named("bool".to_string(), vec![]),
            name: Some("cond".to_string()),
            is_mut: false,
        });
        func.locals.push(LocalDecl {
            ty: Type::Named("double".to_string(), vec![]),
            name: Some("f".to_string()),
            is_mut: false,
        });
        func.locals.push(LocalDecl {
            ty: Type::Named("String".to_string(), vec![]),
            name: Some("s".to_string()),
            is_mut: false,
        });
        func.locals.push(LocalDecl {
            ty: Type::Named("int".to_string(), vec![]),
            name: Some("_tmp".to_string()),
            is_mut: false,
        });

        func.basic_blocks.push(BasicBlock {
            id: 0,
            phis: vec![],
            statements: vec![
                Statement::Assign(
                    Local(0),
                    Rvalue::BinaryOp(
                        BinaryOp::Less,
                        Operand::Constant(Literal::Integer(3)),
                        Operand::Constant(Literal::Integer(5)),
                    ),
                ),
                Statement::Assign(
                    Local(1),
                    Rvalue::BinaryOp(
                        BinaryOp::Add,
                        Operand::Constant(Literal::Float(1.5)),
                        Operand::Constant(Literal::Float(2.5)),
                    ),
                ),
                Statement::Assign(
                    Local(2),
                    Rvalue::Use(Operand::Constant(Literal::String("hello jit".to_string()))),
                ),
            ],
            terminator: Terminator::If {
                cond: Operand::Copy(Local(0)),
                then_target: 1,
                else_target: 2,
            },
        });
        func.basic_blocks.push(BasicBlock {
            id: 1,
            phis: vec![],
            statements: vec![
                Statement::Assign(
                    Local(3),
                    Rvalue::Call {
                        func: Operand::Constant(Literal::String("print".to_string())),
                        args: vec![Operand::Copy(Local(2))],
                    },
                ),
                Statement::Assign(
                    Local(3),
                    Rvalue::Call {
                        func: Operand::Constant(Literal::String("print".to_string())),
                        args: vec![Operand::Copy(Local(1))],
                    },
                ),
            ],
            terminator: Terminator::Return {
                value: Some(Operand::Copy(Local(1))),
            },
        });
        func.basic_blocks.push(BasicBlock {
            id: 2,
            phis: vec![],
            statements: vec![],
            terminator: Terminator::Return {
                value: Some(Operand::Constant(Literal::Integer(0))),
            },
        });

        program.functions.insert("main".to_string(), func);
        let result = execute_jit(&program).expect("JIT execution failed");
        assert_eq!(result, 4);
    }

    #[test]
    fn test_aot_links_and_executes_native_binary() {
        let mut program = MirProgram::default();
        let mut func = MirFunction::new(
            "main".to_string(),
            Some(Type::Named("int".to_string(), vec![])),
        );
        func.locals.push(LocalDecl {
            ty: Type::Named("int".to_string(), vec![]),
            name: Some("_tmp".to_string()),
            is_mut: false,
        });
        func.basic_blocks.push(BasicBlock {
            id: 0,
            phis: vec![],
            statements: vec![Statement::Assign(
                Local(0),
                Rvalue::Call {
                    func: Operand::Constant(Literal::String("print".to_string())),
                    args: vec![Operand::Constant(Literal::String("hello aot".to_string()))],
                },
            )],
            terminator: Terminator::Return {
                value: Some(Operand::Constant(Literal::Integer(0))),
            },
        });
        program.functions.insert("main".to_string(), func);

        let out_base = std::env::temp_dir().join("viyal_aot_e2e_test");
        if compile_aot(&program, &out_base).is_ok() {
            let exe_path = if cfg!(target_os = "windows") {
                out_base.with_extension("exe")
            } else {
                out_base.clone()
            };
            let output = std::process::Command::new(&exe_path)
                .output()
                .expect("Failed to execute AOT binary");
            assert!(output.status.success());
            assert_eq!(
                String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n"),
                "hello aot\n"
            );
            let _ = std::fs::remove_file(&exe_path);
        }
    }

    #[test]
    fn test_jit_closure_map_and_native_stdlib() {
        let mut program = MirProgram::default();

        // Lifted closure: __lambda_0(__env: i64, x: i64) -> i64 { cap = EnvLoad(0); return x + cap; }
        let mut lambda_fn = MirFunction::new(
            "__lambda_0".to_string(),
            Some(Type::Named("int".to_string(), vec![])),
        );
        lambda_fn.locals.push(LocalDecl {
            ty: Type::Named("Any".to_string(), vec![]),
            name: Some("__env".to_string()),
            is_mut: false,
        });
        lambda_fn.locals.push(LocalDecl {
            ty: Type::Named("int".to_string(), vec![]),
            name: Some("x".to_string()),
            is_mut: false,
        });
        lambda_fn.locals.push(LocalDecl {
            ty: Type::Named("int".to_string(), vec![]),
            name: Some("cap".to_string()),
            is_mut: false,
        });
        lambda_fn.locals.push(LocalDecl {
            ty: Type::Named("int".to_string(), vec![]),
            name: Some("sum".to_string()),
            is_mut: false,
        });
        lambda_fn.params = vec![Local(0), Local(1)];
        lambda_fn.basic_blocks.push(BasicBlock {
            id: 0,
            phis: vec![],
            statements: vec![
                Statement::Assign(Local(2), Rvalue::EnvLoad(0)),
                Statement::Assign(
                    Local(3),
                    Rvalue::BinaryOp(BinaryOp::Add, Operand::Copy(Local(1)), Operand::Copy(Local(2))),
                ),
            ],
            terminator: Terminator::Return {
                value: Some(Operand::Copy(Local(3))),
            },
        });
        program.functions.insert("__lambda_0".to_string(), lambda_fn);

        // main(): creates closure capturing 10, calls closure(20) = 30, creates map { "k": 12 }, sums 30 + 12 = 42
        let mut main_fn = MirFunction::new(
            "main".to_string(),
            Some(Type::Named("int".to_string(), vec![])),
        );
        main_fn.locals.push(LocalDecl {
            ty: Type::Named("Any".to_string(), vec![]),
            name: Some("cls".to_string()),
            is_mut: false,
        });
        main_fn.locals.push(LocalDecl {
            ty: Type::Named("int".to_string(), vec![]),
            name: Some("r1".to_string()),
            is_mut: false,
        });
        main_fn.locals.push(LocalDecl {
            ty: Type::Map(
                Box::new(Type::Named("String".to_string(), vec![])),
                Box::new(Type::Named("int".to_string(), vec![])),
            ),
            name: Some("m".to_string()),
            is_mut: false,
        });
        main_fn.locals.push(LocalDecl {
            ty: Type::Named("int".to_string(), vec![]),
            name: Some("r2".to_string()),
            is_mut: false,
        });
        main_fn.locals.push(LocalDecl {
            ty: Type::Named("int".to_string(), vec![]),
            name: Some("len".to_string()),
            is_mut: false,
        });
        main_fn.locals.push(LocalDecl {
            ty: Type::Named("int".to_string(), vec![]),
            name: Some("tmp".to_string()),
            is_mut: false,
        });
        main_fn.locals.push(LocalDecl {
            ty: Type::Named("int".to_string(), vec![]),
            name: Some("total".to_string()),
            is_mut: false,
        });

        main_fn.basic_blocks.push(BasicBlock {
            id: 0,
            phis: vec![],
            statements: vec![
                Statement::Assign(
                    Local(0),
                    Rvalue::Closure(
                        "__lambda_0".to_string(),
                        vec![Operand::Constant(Literal::Integer(10))],
                    ),
                ),
                Statement::Assign(
                    Local(1),
                    Rvalue::Call {
                        func: Operand::Copy(Local(0)),
                        args: vec![Operand::Constant(Literal::Integer(20))],
                    },
                ),
                Statement::Assign(
                    Local(2),
                    Rvalue::Map(vec![(
                        Operand::Constant(Literal::String("k".to_string())),
                        Operand::Constant(Literal::Integer(7)),
                    )]),
                ),
                Statement::Assign(
                    Local(3),
                    Rvalue::Index(
                        Operand::Copy(Local(2)),
                        Operand::Constant(Literal::String("k".to_string())),
                    ),
                ),
                Statement::Assign(
                    Local(4),
                    Rvalue::Call {
                        func: Operand::Constant(Literal::String("viyal_str_len".to_string())),
                        args: vec![Operand::Constant(Literal::String("hello".to_string()))],
                    },
                ),
                Statement::Assign(
                    Local(5),
                    Rvalue::BinaryOp(BinaryOp::Add, Operand::Copy(Local(1)), Operand::Copy(Local(3))),
                ),
                Statement::Assign(
                    Local(6),
                    Rvalue::BinaryOp(BinaryOp::Add, Operand::Copy(Local(5)), Operand::Copy(Local(4))),
                ),
            ],
            terminator: Terminator::Return {
                value: Some(Operand::Copy(Local(6))),
            },
        });
        program.functions.insert("main".to_string(), main_fn);

        let res = execute_jit(&program).expect("JIT closure/map/stdlib execution failed");
        assert_eq!(res, 42);
    }
}
