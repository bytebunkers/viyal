use crate::chunk::Chunk;
use crate::compiler::CompiledProgram;
use crate::opcode::OpCode;
use interpreter::value::Value;
use mir::ir::{Local, MirFunction, MirProgram, Operand, Rvalue, Statement, Terminator};
use std::collections::HashMap;

pub struct MirBytecodeCompiler {
    pub chunk: Chunk,
    pub method_chunks: Vec<Chunk>,
    pub closure_chunks: HashMap<String, (usize, u8)>,
    current_line: usize,
}

impl MirBytecodeCompiler {
    pub fn new() -> Self {
        Self {
            chunk: Chunk::new(),
            method_chunks: Vec::new(),
            closure_chunks: HashMap::new(),
            current_line: 1,
        }
    }

    pub fn compile(mut self, program: &MirProgram) -> Result<CompiledProgram, String> {
        let mut has_main = false;

        // Pre-allocate chunk slots for lifted lambda closures so nested/forward refs work.
        let mut lambda_names: Vec<String> = program
            .functions
            .keys()
            .filter(|n| n.starts_with("__lambda_"))
            .cloned()
            .collect();
        lambda_names.sort();
        for name in &lambda_names {
            let func = &program.functions[name];
            let chunk_idx = self.method_chunks.len();
            self.method_chunks.push(Chunk::new());
            let arity = func.params.len().saturating_sub(1) as u8;
            self.closure_chunks.insert(name.clone(), (chunk_idx, arity));
        }

        // Compile lifted lambda closure bodies into their reserved slots.
        for name in &lambda_names {
            let func = &program.functions[name];
            let (chunk_idx, _) = self.closure_chunks[name];
            let mut func_compiler = MirBytecodeCompiler::new();
            func_compiler.closure_chunks = self.closure_chunks.clone();
            func_compiler.compile_function(func)?;
            let compiled_func = func_compiler.compile_finish();
            self.method_chunks[chunk_idx] = compiled_func.main_chunk;
            self.method_chunks.extend(compiled_func.method_chunks);
        }

        for (class_name, mir_class) in &program.classes {
            let name_idx = self.chunk.add_constant(Value::String(class_name.clone()));
            self.chunk.write(OpCode::OpClass(name_idx), self.current_line);

            for method_name in &mir_class.methods {
                let full_name = format!("{}::{}", class_name, method_name);
                if let Some(func) = program.functions.get(&full_name) {
                    let mut func_compiler = MirBytecodeCompiler::new();
                    func_compiler.closure_chunks = self.closure_chunks.clone();
                    func_compiler.compile_function(func)?;
                    let compiled_func = func_compiler.compile_finish();

                    let chunk_idx = self.method_chunks.len();
                    self.method_chunks.push(compiled_func.main_chunk);
                    self.method_chunks.extend(compiled_func.method_chunks);

                    let meth_name_idx = self.chunk.add_constant(Value::String(method_name.clone()));
                    let arity = if func.params.len() > 0 {
                        func.params.len() - 1
                    } else {
                        0
                    };
                    self.chunk
                        .write(OpCode::OpMethod(meth_name_idx, chunk_idx, arity as u8), self.current_line);
                }
            }

            // Synthesize __init__ for primary constructors when not explicitly defined.
            if !mir_class.fields.is_empty() && !mir_class.methods.iter().any(|m| m == "__init__") {
                let mut init_chunk = Chunk::new();
                for (i, field_name) in mir_class.fields.iter().enumerate() {
                    init_chunk.write(OpCode::OpGetLocal(0), self.current_line);
                    init_chunk.write(OpCode::OpGetLocal(i + 1), self.current_line);
                    let prop_idx = init_chunk.add_constant(Value::String(field_name.clone()));
                    init_chunk.write(OpCode::OpSetProperty(prop_idx), self.current_line);
                    init_chunk.write(OpCode::OpPop, self.current_line);
                }
                init_chunk.write(OpCode::OpGetLocal(0), self.current_line);
                init_chunk.write(OpCode::OpReturn, self.current_line);

                let chunk_idx = self.method_chunks.len();
                self.method_chunks.push(init_chunk);
                let init_name_idx = self.chunk.add_constant(Value::String("__init__".to_string()));
                self.chunk.write(
                    OpCode::OpMethod(init_name_idx, chunk_idx, mir_class.fields.len() as u8),
                    1,
                );
            }

            self.chunk.write(OpCode::OpPop, self.current_line);
        }

        for (name, func) in &program.functions {
            if name.contains("::") || name.starts_with("__lambda_") {
                continue; // Skip methods and lifted lambdas, already processed
            }

            if name == "main" {
                has_main = true;
            }

            let mut func_compiler = MirBytecodeCompiler::new();
            func_compiler.closure_chunks = self.closure_chunks.clone();
            func_compiler.compile_function(func)?;

            let compiled_func = func_compiler.compile_finish();

            let chunk_idx = self.method_chunks.len();
            self.method_chunks.push(compiled_func.main_chunk);
            self.method_chunks.extend(compiled_func.method_chunks);

            let name_idx = self.chunk.add_constant(Value::String(name.clone()));
            self.chunk.write(
                OpCode::OpFunction(name_idx, chunk_idx, func.params.len() as u8),
                1,
            );
        }

        let mut has_test_runner = false;
        let mut has_main_run = false;

        for (name, _) in &program.functions {
            if name == "main" {
                has_main = true;
            } else if name == "__TestRunner::run" {
                has_test_runner = true;
            } else if name == "Main::run" {
                has_main_run = true;
            }
        }

        if has_main {
            let main_name_idx = self.chunk.add_constant(Value::String("main".to_string()));
            self.chunk.write(OpCode::OpCall(main_name_idx, 0), self.current_line);
            self.chunk.write(OpCode::OpPop, self.current_line);
        } else if has_test_runner {
            let main_name_idx = self
                .chunk
                .add_constant(Value::String("__TestRunner".to_string()));
            self.chunk.write(OpCode::OpConstruct(main_name_idx, 0), self.current_line);
            let run_name_idx = self.chunk.add_constant(Value::String("run".to_string()));
            self.chunk.write(OpCode::OpInvoke(run_name_idx, 0), self.current_line);
            self.chunk.write(OpCode::OpPop, self.current_line);
        } else if has_main_run {
            let main_name_idx = self.chunk.add_constant(Value::String("Main".to_string()));
            self.chunk.write(OpCode::OpConstruct(main_name_idx, 0), self.current_line);
            let run_name_idx = self.chunk.add_constant(Value::String("run".to_string()));
            self.chunk.write(OpCode::OpInvoke(run_name_idx, 0), self.current_line);
            self.chunk.write(OpCode::OpPop, self.current_line);
        }

        Ok(self.compile_finish())
    }

    fn compile_function(&mut self, func: &MirFunction) -> Result<(), String> {
        // 1. Allocate stack slots for all locals (including temporaries)
        // Note: The VM pushes arguments onto the stack BEFORE calling the function.
        // So the first `func.params.len()` locals are already on the stack!
        let num_locals_to_allocate = func.locals.len().saturating_sub(func.params.len());

        for _ in 0..num_locals_to_allocate {
            let null_idx = self.chunk.add_constant(Value::Null);
            self.chunk.write(OpCode::OpConstant(null_idx), self.current_line);
        }

        // 2. Compile blocks
        // MIR blocks are linear, but might have arbitrary jumps. We need to track block offsets.
        // For simplicity in MVP, we just emit them in order and patch jumps.
        let mut block_offsets: HashMap<usize, usize> = HashMap::new();
        let mut pending_jumps: Vec<(usize, usize)> = Vec::new(); // (from_offset, to_block_id)

        for block in &func.basic_blocks {
            block_offsets.insert(block.id, self.chunk.code.len());

            for (stmt_idx, stmt) in block.statements.iter().enumerate() {
                self.current_line = func.stmt_line(block.id, stmt_idx);
                self.compile_statement(stmt)?;
            }

            match &block.terminator {
                Terminator::Goto { target } => {
                    let jump_idx = self.chunk.code.len();
                    self.chunk.write(OpCode::OpJump(0), self.current_line); // placeholder
                    pending_jumps.push((jump_idx, *target));
                }
                Terminator::If {
                    cond,
                    then_target,
                    else_target,
                } => {
                    self.compile_operand(cond)?;

                    let false_jump = self.chunk.code.len();
                    self.chunk.write(OpCode::OpJumpIfFalse(0), self.current_line);
                    self.chunk.write(OpCode::OpPop, self.current_line); // pop cond

                    let then_jump = self.chunk.code.len();
                    self.chunk.write(OpCode::OpJump(0), self.current_line); // goto then
                    pending_jumps.push((then_jump, *then_target));

                    // False path
                    self.chunk.patch_jump(false_jump, self.chunk.code.len());
                    self.chunk.write(OpCode::OpPop, self.current_line); // pop cond

                    let else_jump = self.chunk.code.len();
                    self.chunk.write(OpCode::OpJump(0), self.current_line);
                    pending_jumps.push((else_jump, *else_target));
                }
                Terminator::IfOk {
                    val,
                    then_target,
                    else_target,
                } => {
                    self.compile_operand(val)?;

                    let ok_jump = self.chunk.code.len();
                    self.chunk.write(OpCode::OpJumpIfOk(0), self.current_line);
                    self.chunk.write(OpCode::OpPop, self.current_line); // pop err

                    let else_jump = self.chunk.code.len();
                    self.chunk.write(OpCode::OpJump(0), self.current_line);
                    pending_jumps.push((else_jump, *else_target));

                    // Ok path
                    self.chunk.patch_jump(ok_jump, self.chunk.code.len());
                    let then_jump = self.chunk.code.len();
                    self.chunk.write(OpCode::OpJump(0), self.current_line);
                    pending_jumps.push((then_jump, *then_target));
                }
                Terminator::Return { value } => {
                    if let Some(val) = value {
                        self.compile_operand(val)?;
                    } else {
                        let null_idx = self.chunk.add_constant(Value::Null);
                        self.chunk.write(OpCode::OpConstant(null_idx), self.current_line);
                    }
                    self.chunk.write(OpCode::OpReturn, self.current_line);
                }
                Terminator::Unreachable => {
                    self.chunk.write(OpCode::OpReturn, self.current_line); // Safe fallback
                }
            }
        }

        // Patch all pending jumps
        for (jump_offset, target_block_id) in pending_jumps {
            let target_address = *block_offsets
                .get(&target_block_id)
                .ok_or_else(|| format!("Jump target block {} missing in MIR", target_block_id))?;
            self.chunk.patch_jump(jump_offset, target_address);
        }

        Ok(())
    }

    fn compile_statement(&mut self, stmt: &Statement) -> Result<(), String> {
        match stmt {
            Statement::Assign(local, rvalue) => {
                match rvalue {
                    Rvalue::Use(operand) => {
                        self.compile_operand(operand)?;
                    }
                    Rvalue::BinaryOp(op, left, right) => {
                        match op {
                            ast::BinaryOp::And => {
                                self.compile_operand(left)?;
                                self.chunk.write(OpCode::OpDuplicate, self.current_line);
                                let false_jump = self.chunk.code.len();
                                self.chunk.write(OpCode::OpJumpIfFalse(0), self.current_line);
                                self.chunk.write(OpCode::OpPop, self.current_line);
                                self.compile_operand(right)?;
                                self.chunk.patch_jump(false_jump, self.chunk.code.len());
                            }
                            ast::BinaryOp::Or => {
                                self.compile_operand(left)?;
                                self.chunk.write(OpCode::OpDuplicate, self.current_line);
                                let check_right_jump = self.chunk.code.len();
                                self.chunk.write(OpCode::OpJumpIfFalse(0), self.current_line);
                                let end_jump = self.chunk.code.len();
                                self.chunk.write(OpCode::OpJump(0), self.current_line);
                                self.chunk.patch_jump(check_right_jump, self.chunk.code.len());
                                self.chunk.write(OpCode::OpPop, self.current_line);
                                self.compile_operand(right)?;
                                self.chunk.patch_jump(end_jump, self.chunk.code.len());
                            }
                            _ => {
                                self.compile_operand(left)?;
                                self.compile_operand(right)?;
                                match op {
                                    ast::BinaryOp::Add => self.chunk.write(OpCode::OpAdd, self.current_line),
                                    ast::BinaryOp::Sub => self.chunk.write(OpCode::OpSubtract, self.current_line),
                                    ast::BinaryOp::Mul => self.chunk.write(OpCode::OpMultiply, self.current_line),
                                    ast::BinaryOp::Div => self.chunk.write(OpCode::OpDivide, self.current_line),
                                    ast::BinaryOp::Eq => self.chunk.write(OpCode::OpEqual, self.current_line),
                                    ast::BinaryOp::NotEq => self.chunk.write(OpCode::OpNotEqual, self.current_line),
                                    ast::BinaryOp::Less => self.chunk.write(OpCode::OpLess, self.current_line),
                                    ast::BinaryOp::Greater => self.chunk.write(OpCode::OpGreater, self.current_line),
                                    ast::BinaryOp::LessEq => self.chunk.write(OpCode::OpLessEqual, self.current_line),
                                    ast::BinaryOp::GreaterEq => {
                                        self.chunk.write(OpCode::OpGreaterEqual, self.current_line)
                                    }
                                    _ => {
                                        return Err(format!(
                                            "Unsupported binary op in MIR: {:?}",
                                            op
                                        ))
                                    }
                                }
                            }
                        }
                    }
                    Rvalue::Call { func, args } => {
                        if let Operand::Copy(Local(_)) = func {
                            self.compile_operand(func)?;
                            for arg in args {
                                self.compile_operand(arg)?;
                            }
                            self.chunk.write(OpCode::OpCallValue(args.len() as u8), self.current_line);
                        } else if let Operand::Constant(ast::Literal::String(name)) = func {
                            if name == "print" {
                                for arg in args {
                                    self.compile_operand(arg)?;
                                }
                                self.chunk.write(OpCode::OpPrint, self.current_line);
                            } else if name == "error" {
                                for arg in args {
                                    self.compile_operand(arg)?;
                                }
                                self.chunk.write(OpCode::OpError, self.current_line);
                            } else if let Some((mod_name, method_name)) =
                                name.strip_prefix("viyal_").and_then(|r| r.split_once('_'))
                            {
                                let mod_idx = self
                                    .chunk
                                    .add_constant(Value::String(mod_name.to_string()));
                                self.chunk.write(OpCode::OpGetGlobal(mod_idx), self.current_line);
                                for arg in args {
                                    self.compile_operand(arg)?;
                                }
                                let method_idx = self
                                    .chunk
                                    .add_constant(Value::String(method_name.to_string()));
                                self.chunk
                                    .write(OpCode::OpInvoke(method_idx, args.len() as u8), self.current_line);
                            } else {
                                for arg in args {
                                    self.compile_operand(arg)?;
                                }
                                let name_idx = self.chunk.add_constant(Value::String(name.clone()));
                                self.chunk
                                    .write(OpCode::OpCall(name_idx, args.len() as u8), self.current_line);
                            }
                        }
                    }
                    Rvalue::Array(elements) => {
                        for el in elements {
                            self.compile_operand(el)?;
                        }
                        self.chunk.write(OpCode::OpArray(elements.len()), self.current_line);
                    }
                    Rvalue::Map(pairs) => {
                        for (k, v) in pairs {
                            self.compile_operand(k)?;
                            self.compile_operand(v)?;
                        }
                        self.chunk.write(OpCode::OpMap(pairs.len()), self.current_line);
                    }
                    Rvalue::PropertyAccess(obj, prop) => {
                        self.compile_operand(obj)?;
                        let prop_idx = self.chunk.add_constant(Value::String(prop.clone()));
                        self.chunk.write(OpCode::OpGetProperty(prop_idx), self.current_line);
                    }
                    Rvalue::PropertyAssign(obj, prop, val) => {
                        self.compile_operand(obj)?;
                        self.compile_operand(val)?;
                        let prop_idx = self.chunk.add_constant(Value::String(prop.clone()));
                        self.chunk.write(OpCode::OpSetProperty(prop_idx), self.current_line);
                    }
                    Rvalue::MethodCall(obj, method, args) => {
                        self.compile_operand(obj)?;
                        for arg in args {
                            self.compile_operand(arg)?;
                        }
                        let meth_idx = self.chunk.add_constant(Value::String(method.clone()));
                        self.chunk
                            .write(OpCode::OpInvoke(meth_idx, args.len() as u8), self.current_line);
                    }
                    Rvalue::Length(obj) => {
                        self.compile_operand(obj)?;
                        self.chunk.write(OpCode::OpLength, self.current_line);
                    }
                    Rvalue::Index(arr, idx) => {
                        self.compile_operand(arr)?;
                        self.compile_operand(idx)?;
                        self.chunk.write(OpCode::OpIndex, self.current_line);
                    }
                    Rvalue::IndexAssign(arr, idx, val) => {
                        self.compile_operand(arr)?;
                        self.compile_operand(idx)?;
                        self.compile_operand(val)?;
                        self.chunk.write(OpCode::OpIndexSet, self.current_line);
                    }
                    Rvalue::Try(inner) => {
                        self.compile_operand(inner)?;
                        self.chunk.write(OpCode::OpTry, self.current_line);
                    }
                    Rvalue::Await(inner) => {
                        self.compile_operand(inner)?;
                        self.chunk.write(OpCode::OpAwait, self.current_line);
                    }
                    Rvalue::New(class_name, args) => {
                        for arg in args {
                            self.compile_operand(arg)?;
                        }
                        let class_idx = self.chunk.add_constant(Value::String(class_name.clone()));
                        self.chunk
                            .write(OpCode::OpConstruct(class_idx, args.len() as u8), self.current_line);
                    }
                    Rvalue::Closure(lambda_name, captures) => {
                        let &(chunk_idx, arity) = self
                            .closure_chunks
                            .get(lambda_name)
                            .ok_or_else(|| format!("Unknown MIR closure '{}'", lambda_name))?;
                        for cap in captures {
                            self.compile_operand(cap)?;
                        }
                        self.chunk
                            .write(OpCode::OpClosure(chunk_idx, arity, captures.len() as u8), self.current_line);
                    }
                    Rvalue::EnvLoad(idx) => {
                        self.chunk.write(OpCode::OpGetCapture(*idx), self.current_line);
                    }
                }

                // Store result in local
                self.chunk.write(OpCode::OpSetLocal(local.0), self.current_line);
                self.chunk.write(OpCode::OpPop, self.current_line); // OpSetLocal leaves value on stack, so pop it
            }
        }
        Ok(())
    }

    fn compile_operand(&mut self, operand: &Operand) -> Result<(), String> {
        match operand {
            Operand::Constant(lit) => {
                let val = match lit {
                    ast::Literal::Integer(i) => Value::Integer(*i),
                    ast::Literal::Float(f) => Value::Float(*f),
                    ast::Literal::String(s) => Value::String(s.clone()),
                    ast::Literal::Boolean(b) => Value::Boolean(*b),
                    ast::Literal::Null => Value::Null,
                };
                let idx = self.chunk.add_constant(val);
                self.chunk.write(OpCode::OpConstant(idx), self.current_line);
            }
            Operand::Copy(local) => {
                self.chunk.write(OpCode::OpGetLocal(local.0), self.current_line);
            }
        }
        Ok(())
    }

    pub fn compile_finish(self) -> CompiledProgram {
        CompiledProgram {
            main_chunk: self.chunk,
            method_chunks: self.method_chunks,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mir::ir::{BasicBlock, Local, LocalDecl, MirFunction, MirProgram, Terminator};
    use std::collections::HashMap;

    #[test]
    fn test_mir_compiler_logical_and_or_and_dynamic_call() {
        let int_ty = ast::Type::Named("int".to_string(), vec![]);
        let bool_ty = ast::Type::Named("bool".to_string(), vec![]);
        let func = MirFunction {
            name: "main".to_string(),
            params: vec![Local(0)],
            locals: vec![
                LocalDecl {
                    ty: int_ty.clone(),
                    name: Some("cb".to_string()),
                    is_mut: false,
                },
                LocalDecl {
                    ty: bool_ty.clone(),
                    name: None,
                    is_mut: false,
                },
                LocalDecl {
                    ty: bool_ty,
                    name: None,
                    is_mut: false,
                },
                LocalDecl {
                    ty: int_ty,
                    name: None,
                    is_mut: false,
                },
            ],
            return_type: None,
            spans: {
                let mut s = HashMap::new();
                s.insert((0, 0), 42);
                s
            },
            basic_blocks: vec![BasicBlock {
                id: 0,
                phis: vec![],
                statements: vec![
                    Statement::Assign(
                        Local(1),
                        Rvalue::BinaryOp(
                            ast::BinaryOp::And,
                            Operand::Constant(ast::Literal::Boolean(true)),
                            Operand::Constant(ast::Literal::Boolean(false)),
                        ),
                    ),
                    Statement::Assign(
                        Local(2),
                        Rvalue::BinaryOp(
                            ast::BinaryOp::Or,
                            Operand::Constant(ast::Literal::Boolean(false)),
                            Operand::Constant(ast::Literal::Boolean(true)),
                        ),
                    ),
                    Statement::Assign(
                        Local(3),
                        Rvalue::Call {
                            func: Operand::Copy(Local(0)),
                            args: vec![Operand::Constant(ast::Literal::Integer(7))],
                        },
                    ),
                ],
                terminator: Terminator::Return {
                    value: Some(Operand::Copy(Local(3))),
                },
            }],
        };

        let mut functions = HashMap::new();
        functions.insert("main".to_string(), func);

        let program = MirProgram {
            functions,
            classes: HashMap::new(),
        };

        let compiler = MirBytecodeCompiler::new();
        let compiled = compiler
            .compile(&program)
            .expect("MIR compilation should succeed for And/Or/dynamic call");

        let func_code = &compiled.method_chunks[0].code;
        assert!(func_code.contains(&OpCode::OpDuplicate));
        assert!(!func_code.contains(&OpCode::OpJumpIfFalse(0)));
        assert!(func_code.contains(&OpCode::OpCallValue(1)));
        assert!(compiled.method_chunks[0].lines.contains(&42));
    }
}
