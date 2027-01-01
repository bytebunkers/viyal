use crate::ir::*;
use ast::{Literal, MatchPattern, Type};
use hir::{HirDecl, HirExpr, HirProgram, HirStmt};
use std::collections::HashMap;

pub struct MirBuilder {
    program: MirProgram,
    current_func: Option<MirFunction>,
    current_block: usize,
    current_line: usize,
    scopes: Vec<HashMap<String, Local>>,
    lambda_counter: usize,
}

impl Default for MirBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl MirBuilder {
    pub fn new() -> Self {
        Self {
            program: MirProgram::default(),
            current_func: None,
            current_block: 0,
            current_line: 1,
            scopes: vec![HashMap::new()],
            lambda_counter: 0,
        }
    }

    fn enter_scope(&mut self) {
        self.scopes.push(HashMap::new());
    }

    fn exit_scope(&mut self) {
        if self.scopes.len() > 1 {
            self.scopes.pop();
        }
    }

    fn clear_scopes(&mut self) {
        self.scopes.clear();
        self.scopes.push(HashMap::new());
    }

    fn define_local(&mut self, name: String, local: Local) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name, local);
        }
    }

    fn lookup_local(&self, name: &str) -> Option<Local> {
        for scope in self.scopes.iter().rev() {
            if let Some(local) = scope.get(name) {
                return Some(*local);
            }
        }
        None
    }

    pub fn build(self, ast_program: &ast::Program) -> MirProgram {
        let hir_program = hir::lower_ast(ast_program);
        self.build_from_hir(&hir_program)
    }

    pub fn build_from_hir(mut self, hir_program: &HirProgram) -> MirProgram {
        for decl in &hir_program.declarations {
            self.visit_decl(&decl.node);
        }

        // Entry Point Generation for class-based `Main.run()` programs
        if self.program.functions.contains_key("Main::run") && !self.program.functions.contains_key("main") {
            let mut main_func = MirFunction::new(
                "main".to_string(),
                Some(Type::Named("int".to_string(), vec![])),
            );

            let obj_local = Local(0);
            main_func.locals.push(LocalDecl {
                ty: Type::Named("Main".to_string(), vec![]),
                name: Some("main_obj".to_string()),
                is_mut: false,
            });

            let mut block = BasicBlock {
                id: 0,
                phis: Vec::new(),
                statements: Vec::new(),
                terminator: Terminator::Unreachable,
            };

            block.statements.push(Statement::Assign(
                obj_local,
                Rvalue::New("Main".to_string(), Vec::new()),
            ));

            let call_res = Local(1);
            main_func.locals.push(LocalDecl {
                ty: Type::Named("Any".to_string(), vec![]),
                name: Some("res".to_string()),
                is_mut: false,
            });

            block.statements.push(Statement::Assign(
                call_res,
                Rvalue::MethodCall(Operand::Copy(obj_local), "run".to_string(), Vec::new()),
            ));

            block.terminator = Terminator::Return {
                value: Some(Operand::Constant(Literal::Integer(0))),
            };
            main_func.basic_blocks.push(block);

            self.program.functions.insert("main".to_string(), main_func);
        }

        self.program
    }

    fn visit_decl(&mut self, decl: &HirDecl) {
        match decl {
            HirDecl::Function(method, _) => {
                let mut func = MirFunction::new(method.name.clone(), method.return_type.clone());

                self.clear_scopes();
                for param in &method.params {
                    let local_idx = func.locals.len();
                    func.locals.push(LocalDecl {
                        ty: param.param_type.clone(),
                        name: Some(param.name.clone()),
                        is_mut: false,
                    });
                    self.define_local(param.name.clone(), Local(local_idx));
                    func.params.push(Local(local_idx));
                }

                func.basic_blocks.push(BasicBlock {
                    id: 0,
                    phis: Vec::new(),
                    statements: Vec::new(),
                    terminator: Terminator::Unreachable,
                });

                self.current_func = Some(func);
                self.current_block = 0;

                self.visit_stmt(&method.body.node);

                let mut func = self.current_func.take().unwrap();
                let last_block = &mut func.basic_blocks[self.current_block];
                if matches!(last_block.terminator, Terminator::Unreachable) {
                    last_block.terminator = Terminator::Return { value: None };
                }

                self.program.functions.insert(func.name.clone(), func);
            }
            HirDecl::Import { .. } | HirDecl::VarDecl { .. } => {}
            HirDecl::Class {
                name,
                fields,
                primary_constructor,
                methods,
                ..
            } => {
                let mut class_methods = Vec::new();
                let mut class_fields = Vec::new();

                for param in primary_constructor {
                    class_fields.push(param.name.clone());
                }
                for field in fields {
                    if !class_fields.contains(&field.name) {
                        class_fields.push(field.name.clone());
                    }
                }

                for method in methods {
                    let method_name = method.name.clone();
                    class_methods.push(method_name.clone());
                    let mut func = MirFunction::new(
                        format!("{}::{}", name, method_name),
                        method.return_type.clone(),
                    );

                    self.clear_scopes();

                    // Add 'this' param
                    let this_idx = func.locals.len();
                    func.locals.push(LocalDecl {
                        ty: Type::Named(name.clone(), Vec::new()),
                        name: Some("this".to_string()),
                        is_mut: false,
                    });
                    self.define_local("this".to_string(), Local(this_idx));
                    func.params.push(Local(this_idx));

                    for param in &method.params {
                        let local_idx = func.locals.len();
                        func.locals.push(LocalDecl {
                            ty: param.param_type.clone(),
                            name: Some(param.name.clone()),
                            is_mut: false,
                        });
                        self.define_local(param.name.clone(), Local(local_idx));
                        func.params.push(Local(local_idx));
                    }

                    func.basic_blocks.push(BasicBlock {
                        id: 0,
                        phis: Vec::new(),
                        statements: Vec::new(),
                        terminator: Terminator::Unreachable,
                    });

                    self.current_func = Some(func);
                    self.current_block = 0;

                    self.visit_stmt(&method.body.node);

                    let mut func = self.current_func.take().unwrap();
                    let last_block = &mut func.basic_blocks[self.current_block];
                    if matches!(last_block.terminator, Terminator::Unreachable) {
                        last_block.terminator = Terminator::Return { value: None };
                    }
                    self.program.functions.insert(func.name.clone(), func);
                }

                self.program.classes.insert(
                    name.clone(),
                    MirClass {
                        name: name.clone(),
                        fields: class_fields,
                        methods: class_methods,
                    },
                );
            }
        }
    }

    fn infer_operand_type(&self, op: &Operand) -> Type {
        match op {
            Operand::Constant(lit) => match lit {
                Literal::Integer(_) => Type::Named("int".to_string(), Vec::new()),
                Literal::Float(_) => Type::Named("double".to_string(), Vec::new()),
                Literal::Boolean(_) => Type::Named("bool".to_string(), Vec::new()),
                Literal::String(_) => Type::Named("String".to_string(), Vec::new()),
                Literal::Null => Type::Named("Any".to_string(), Vec::new()),
            },
            Operand::Copy(local) => self
                .current_func
                .as_ref()
                .and_then(|f| f.locals.get(local.0))
                .map(|d| d.ty.clone())
                .unwrap_or_else(|| Type::Named("Any".to_string(), Vec::new())),
        }
    }

    fn visit_stmt(&mut self, stmt: &HirStmt) {
        match stmt {
            HirStmt::Expr(expr) => {
                if expr.span.start > 0 {
                    self.current_line = expr.span.start;
                }
                let _ = self.visit_expr(&expr.node);
            }
            HirStmt::VarDecl {
                name,
                type_annot,
                initializer,
                ..
            } => {
                if let Some(init) = initializer {
                    if init.span.start > 0 {
                        self.current_line = init.span.start;
                    }
                }
                let init_op = initializer.as_ref().map(|init| self.visit_expr(&init.node));
                let ty = type_annot.clone().unwrap_or_else(|| {
                    init_op
                        .as_ref()
                        .map(|op| self.infer_operand_type(op))
                        .unwrap_or_else(|| Type::Named("Any".to_string(), Vec::new()))
                });
                let local = self.add_local(ty, Some(name.clone()));
                self.define_local(name.clone(), local);

                if let Some(operand) = init_op {
                    self.add_statement(Statement::Assign(local, Rvalue::Use(operand)));
                }
            }
            HirStmt::Block(stmts) => {
                self.enter_scope();
                for s in stmts {
                    self.visit_stmt(&s.node);
                }
                self.exit_scope();
            }
            HirStmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                let cond_op = self.visit_expr(&condition.node);

                let then_block_id = self.new_block();
                let else_block_id = if else_branch.is_some() {
                    self.new_block()
                } else {
                    0
                };
                let merge_block_id = self.new_block();

                let actual_else = if else_branch.is_some() {
                    else_block_id
                } else {
                    merge_block_id
                };

                self.set_terminator(Terminator::If {
                    cond: cond_op,
                    then_target: then_block_id,
                    else_target: actual_else,
                });

                self.current_block = then_block_id;
                self.visit_stmt(&then_branch.node);
                self.set_terminator(Terminator::Goto {
                    target: merge_block_id,
                });

                if let Some(else_br) = else_branch {
                    self.current_block = else_block_id;
                    self.visit_stmt(&else_br.node);
                    self.set_terminator(Terminator::Goto {
                        target: merge_block_id,
                    });
                }

                self.current_block = merge_block_id;
            }
            HirStmt::Return(opt_expr) => {
                let ret_val = opt_expr.as_ref().map(|expr| self.visit_expr(&expr.node));
                self.set_terminator(Terminator::Return { value: ret_val });
                let new_block = self.new_block();
                self.current_block = new_block;
            }
            HirStmt::While { condition, body } => {
                let cond_block_id = self.new_block();
                let body_block_id = self.new_block();
                let exit_block_id = self.new_block();

                self.set_terminator(Terminator::Goto {
                    target: cond_block_id,
                });

                self.current_block = cond_block_id;
                let cond_op = self.visit_expr(&condition.node);
                self.set_terminator(Terminator::If {
                    cond: cond_op,
                    then_target: body_block_id,
                    else_target: exit_block_id,
                });

                self.current_block = body_block_id;
                self.visit_stmt(&body.node);
                self.set_terminator(Terminator::Goto {
                    target: cond_block_id,
                });

                self.current_block = exit_block_id;
            }
        }
    }

    fn visit_expr(&mut self, expr: &HirExpr) -> Operand {
        match expr {
            HirExpr::Literal(lit) => Operand::Constant(lit.clone()),
            HirExpr::Identifier(name) => {
                if let Some(local) = self.lookup_local(name) {
                    Operand::Copy(local)
                } else {
                    Operand::Copy(Local(0))
                }
            }
            HirExpr::Binary(left, op, right) => {
                if *op == ast::BinaryOp::Assign {
                    if let HirExpr::Identifier(name) = &left.node {
                        let r_op = self.visit_expr(&right.node);
                        if let Some(local) = self.lookup_local(name) {
                            self.add_statement(Statement::Assign(local, Rvalue::Use(r_op.clone())));
                            return Operand::Copy(local);
                        }
                        return r_op;
                    }
                }
                let l_op = self.visit_expr(&left.node);
                let r_op = self.visit_expr(&right.node);
                let res_ty = match op {
                    ast::BinaryOp::Eq
                    | ast::BinaryOp::NotEq
                    | ast::BinaryOp::Less
                    | ast::BinaryOp::Greater
                    | ast::BinaryOp::LessEq
                    | ast::BinaryOp::GreaterEq => Type::Named("bool".to_string(), Vec::new()),
                    _ => self.infer_operand_type(&l_op),
                };

                let local = self.add_local(res_ty, None);
                self.add_statement(Statement::Assign(
                    local,
                    Rvalue::BinaryOp(op.clone(), l_op, r_op),
                ));
                Operand::Copy(local)
            }
            HirExpr::Call(callee, args) => {
                if let HirExpr::PropertyAccess(obj, method_name) = &callee.node {
                    if let HirExpr::Identifier(mod_name) = &obj.node {
                        if matches!(
                            mod_name.as_str(),
                            "math"
                                | "fs"
                                | "str"
                                | "time"
                                | "os"
                                | "json"
                                | "http"
                                | "path"
                                | "process"
                                | "channel"
                                | "collections"
                                | "encoding"
                                | "log"
                                | "csv"
                                | "url"
                                | "crypto"
                                | "bits"
                                | "text"
                                | "stats"
                                | "validate"
                                | "ini"
                                | "bytes"
                        ) {
                            let mut arg_ops = Vec::new();
                            for arg in args {
                                arg_ops.push(self.visit_expr(&arg.node));
                            }
                            let ret_ty = match (mod_name.as_str(), method_name.as_str()) {
                                ("str", "len")
                                | ("math", "abs")
                                | ("math", "min")
                                | ("math", "max")
                                | ("time", "nowMillis")
                                | ("encoding", "fnv1a") => {
                                    Type::Named("int".to_string(), Vec::new())
                                }
                                ("math", "sqrt")
                                | ("math", "pow")
                                | ("math", "floor")
                                | ("math", "ceil") => {
                                    Type::Named("double".to_string(), Vec::new())
                                }
                                ("str", "contains")
                                | ("fs", "exists")
                                | ("collections", "contains")
                                | ("collections", "hasKey") => {
                                    Type::Named("bool".to_string(), Vec::new())
                                }
                                ("fs", "readText")
                                | ("json", "stringify")
                                | ("encoding", "hexEncode")
                                | ("encoding", "hexDecode")
                                | ("encoding", "base64Encode")
                                | ("encoding", "base64Decode")
                                | ("csv", "stringifyRow")
                                | ("url", "encode")
                                | ("url", "decode")
                                | ("crypto", "sha256")
                                | ("crypto", "uuid") => {
                                    Type::Named("String".to_string(), Vec::new())
                                }
                                ("collections", "keys") => Type::Array(Box::new(Type::Named(
                                    "String".to_string(),
                                    Vec::new(),
                                ))),
                                ("collections", "range")
                                | ("collections", "reverse")
                                | ("collections", "unique") => {
                                    Type::Array(Box::new(Type::Named("int".to_string(), Vec::new())))
                                }
                                _ => Type::Named("Any".to_string(), Vec::new()),
                            };
                            let local = self.add_local(ret_ty, None);
                            self.add_statement(Statement::Assign(
                                local,
                                Rvalue::Call {
                                    func: Operand::Constant(Literal::String(format!(
                                        "viyal_{}_{}",
                                        mod_name, method_name
                                    ))),
                                    args: arg_ops,
                                },
                            ));
                            return Operand::Copy(local);
                        }
                    }
                    let obj_op = self.visit_expr(&obj.node);
                    let mut arg_ops = Vec::new();
                    for arg in args {
                        arg_ops.push(self.visit_expr(&arg.node));
                    }
                    let local = self.add_local(Type::Named("Any".to_string(), Vec::new()), None);
                    self.add_statement(Statement::Assign(
                        local,
                        Rvalue::MethodCall(obj_op, method_name.clone(), arg_ops),
                    ));
                    Operand::Copy(local)
                } else if let HirExpr::Identifier(func_name) = &callee.node {
                    let mut arg_ops = Vec::new();
                    for arg in args {
                        arg_ops.push(self.visit_expr(&arg.node));
                    }
                    let target_op = if let Some(closure_local) = self.lookup_local(func_name) {
                        Operand::Copy(closure_local)
                    } else {
                        Operand::Constant(Literal::String(func_name.clone()))
                    };
                    let ret_ty = self
                        .program
                        .functions
                        .get(func_name)
                        .and_then(|f| f.return_type.clone())
                        .unwrap_or_else(|| Type::Named("Any".to_string(), Vec::new()));
                    let local = self.add_local(ret_ty, None);
                    self.add_statement(Statement::Assign(
                        local,
                        Rvalue::Call {
                            func: target_op,
                            args: arg_ops,
                        },
                    ));
                    Operand::Copy(local)
                } else {
                    let func_op = self.visit_expr(&callee.node);
                    let mut arg_ops = Vec::new();
                    for arg in args {
                        arg_ops.push(self.visit_expr(&arg.node));
                    }
                    let local = self.add_local(Type::Named("Any".to_string(), Vec::new()), None);
                    self.add_statement(Statement::Assign(
                        local,
                        Rvalue::Call {
                            func: func_op,
                            args: arg_ops,
                        },
                    ));
                    Operand::Copy(local)
                }
            }
            HirExpr::New(class_name, args) => {
                let mut arg_ops = Vec::new();
                for arg in args {
                    arg_ops.push(self.visit_expr(&arg.node));
                }
                let local = self.add_local(Type::Named(class_name.clone(), Vec::new()), None);
                self.add_statement(Statement::Assign(
                    local,
                    Rvalue::New(class_name.clone(), arg_ops),
                ));
                Operand::Copy(local)
            }
            HirExpr::Array(elements) => {
                let mut ops = Vec::new();
                for el in elements {
                    ops.push(self.visit_expr(&el.node));
                }
                let local = self.add_local(Type::Named("Any".to_string(), Vec::new()), None);
                self.add_statement(Statement::Assign(local, Rvalue::Array(ops)));
                Operand::Copy(local)
            }
            HirExpr::Map(pairs) => {
                let mut ops = Vec::new();
                for (k, v) in pairs {
                    let k_op = self.visit_expr(&k.node);
                    let v_op = self.visit_expr(&v.node);
                    ops.push((k_op, v_op));
                }
                let local = self.add_local(
                    Type::Map(
                        Box::new(Type::Named("String".to_string(), Vec::new())),
                        Box::new(Type::Named("Any".to_string(), Vec::new())),
                    ),
                    None,
                );
                self.add_statement(Statement::Assign(local, Rvalue::Map(ops)));
                Operand::Copy(local)
            }
            HirExpr::Length(inner) => {
                let inner_op = self.visit_expr(&inner.node);
                let local = self.add_local(Type::Named("int".to_string(), Vec::new()), None);
                self.add_statement(Statement::Assign(local, Rvalue::Length(inner_op)));
                Operand::Copy(local)
            }
            HirExpr::PropertyAccess(obj, prop) => {
                let obj_op = self.visit_expr(&obj.node);
                let local = self.add_local(Type::Named("Any".to_string(), Vec::new()), None);
                self.add_statement(Statement::Assign(
                    local,
                    Rvalue::PropertyAccess(obj_op, prop.clone()),
                ));
                Operand::Copy(local)
            }
            HirExpr::PropertyAssign(obj, prop, value) => {
                let obj_op = self.visit_expr(&obj.node);
                let val_op = self.visit_expr(&value.node);
                let local = self.add_local(self.infer_operand_type(&val_op), None);
                self.add_statement(Statement::Assign(
                    local,
                    Rvalue::PropertyAssign(obj_op, prop.clone(), val_op),
                ));
                Operand::Copy(local)
            }
            HirExpr::Match(subject, arms) => {
                let subject_op = self.visit_expr(&subject.node);
                let result_local = self.add_local(Type::Named("Any".to_string(), Vec::new()), None);
                let merge_block_id = self.new_block();

                for (pattern, arm_expr) in arms {
                    let body_block_id = self.new_block();
                    let next_test_block_id = self.new_block();

                    let mut bound_name: Option<(String, Local)> = None;
                    match pattern {
                        MatchPattern::CatchAll => {
                            self.set_terminator(Terminator::Goto {
                                target: body_block_id,
                            });
                        }
                        MatchPattern::Literal(lit) => {
                            let cond_local =
                                self.add_local(Type::Named("bool".to_string(), Vec::new()), None);
                            self.add_statement(Statement::Assign(
                                cond_local,
                                Rvalue::BinaryOp(
                                    ast::BinaryOp::Eq,
                                    subject_op.clone(),
                                    Operand::Constant(lit.clone()),
                                ),
                            ));
                            self.set_terminator(Terminator::If {
                                cond: Operand::Copy(cond_local),
                                then_target: body_block_id,
                                else_target: next_test_block_id,
                            });
                        }
                        MatchPattern::Identifier(name) => {
                            let bound_local = self.add_local(
                                self.infer_operand_type(&subject_op),
                                Some(name.clone()),
                            );
                            self.add_statement(Statement::Assign(
                                bound_local,
                                Rvalue::Use(subject_op.clone()),
                            ));
                            bound_name = Some((name.clone(), bound_local));
                            self.set_terminator(Terminator::Goto {
                                target: body_block_id,
                            });
                        }
                    }

                    self.current_block = body_block_id;
                    self.enter_scope();
                    if let Some((b_name, b_local)) = bound_name {
                        self.define_local(b_name, b_local);
                    }
                    let body_val = self.visit_expr(&arm_expr.node);
                    self.exit_scope();
                    self.add_statement(Statement::Assign(result_local, Rvalue::Use(body_val)));
                    self.set_terminator(Terminator::Goto {
                        target: merge_block_id,
                    });

                    self.current_block = next_test_block_id;
                }

                self.current_block = merge_block_id;
                Operand::Copy(result_local)
            }
            HirExpr::Try(inner) => {
                let inner_op = self.visit_expr(&inner.node);
                let local = self.add_local(Type::Named("Any".to_string(), Vec::new()), None);
                self.add_statement(Statement::Assign(local, Rvalue::Try(inner_op)));
                Operand::Copy(local)
            }
            HirExpr::Await(inner) => {
                let inner_op = self.visit_expr(&inner.node);
                let local = self.add_local(Type::Named("Any".to_string(), Vec::new()), None);
                self.add_statement(Statement::Assign(local, Rvalue::Await(inner_op)));
                Operand::Copy(local)
            }
            HirExpr::Lambda {
                params,
                return_type,
                body,
            } => {
                let lambda_id = self.lambda_counter;
                self.lambda_counter += 1;
                let lambda_name = format!("__lambda_{}", lambda_id);

                // Find captured outer variables
                let mut bound: std::collections::HashSet<String> =
                    params.iter().map(|p| p.name.clone()).collect();
                let mut free_vars = Vec::new();
                Self::collect_free_hir_vars_stmt(&body.node, &mut bound, &mut free_vars);

                let mut captured_ops = Vec::new();
                let mut captured_entries: Vec<(String, Type)> = Vec::new();
                for var_name in free_vars {
                    if let Some(outer_local) = self.lookup_local(&var_name) {
                        let ty = self
                            .current_func
                            .as_ref()
                            .and_then(|f| f.locals.get(outer_local.0))
                            .map(|d| d.ty.clone())
                            .unwrap_or_else(|| Type::Named("Any".to_string(), Vec::new()));
                        captured_ops.push(Operand::Copy(outer_local));
                        captured_entries.push((var_name, ty));
                    }
                }

                // Save outer function state
                let saved_func = self.current_func.take();
                let saved_block = self.current_block;
                let saved_scopes = std::mem::replace(&mut self.scopes, vec![HashMap::new()]);

                // Build lifted MirFunction: (env_ptr, param_0, param_1, ...)
                let ret_ty = return_type
                    .clone()
                    .or_else(|| Some(Type::Named("int".to_string(), Vec::new())));
                let mut lambda_fn = MirFunction::new(lambda_name.clone(), ret_ty);

                let env_idx = lambda_fn.locals.len();
                lambda_fn.locals.push(LocalDecl {
                    ty: Type::Named("Any".to_string(), Vec::new()),
                    name: Some("__env".to_string()),
                    is_mut: false,
                });
                lambda_fn.params.push(Local(env_idx));

                for p in params {
                    let idx = lambda_fn.locals.len();
                    lambda_fn.locals.push(LocalDecl {
                        ty: p.param_type.clone(),
                        name: Some(p.name.clone()),
                        is_mut: false,
                    });
                    self.define_local(p.name.clone(), Local(idx));
                    lambda_fn.params.push(Local(idx));
                }

                lambda_fn.basic_blocks.push(BasicBlock {
                    id: 0,
                    phis: Vec::new(),
                    statements: Vec::new(),
                    terminator: Terminator::Unreachable,
                });

                self.current_func = Some(lambda_fn);
                self.current_block = 0;

                for (i, (cap_name, cap_ty)) in captured_entries.into_iter().enumerate() {
                    let cap_local = self.add_local(cap_ty, Some(cap_name.clone()));
                    self.define_local(cap_name, cap_local);
                    self.add_statement(Statement::Assign(cap_local, Rvalue::EnvLoad(i)));
                }

                self.visit_stmt(&body.node);

                let mut finished_fn = self.current_func.take().unwrap();
                let last_block = &mut finished_fn.basic_blocks[self.current_block];
                if matches!(last_block.terminator, Terminator::Unreachable) {
                    last_block.terminator = Terminator::Return { value: None };
                }
                self.program.functions.insert(lambda_name.clone(), finished_fn);

                // Restore outer function state
                self.current_func = saved_func;
                self.current_block = saved_block;
                self.scopes = saved_scopes;

                let closure_local = self.add_local(
                    Type::Function(
                        params.iter().map(|p| p.param_type.clone()).collect(),
                        Box::new(
                            return_type
                                .clone()
                                .unwrap_or_else(|| Type::Named("int".to_string(), Vec::new())),
                        ),
                    ),
                    None,
                );
                self.add_statement(Statement::Assign(
                    closure_local,
                    Rvalue::Closure(lambda_name, captured_ops),
                ));
                Operand::Copy(closure_local)
            }
            HirExpr::UnwrapOrElse(inner, block) => {
                let inner_op = self.visit_expr(&inner.node);
                let result_local = self.add_local(Type::Named("Any".to_string(), Vec::new()), None);

                let ok_block_id = self.new_block();
                let err_block_id = self.new_block();
                let merge_block_id = self.new_block();

                self.set_terminator(Terminator::IfOk {
                    val: inner_op.clone(),
                    then_target: ok_block_id,
                    else_target: err_block_id,
                });

                self.current_block = ok_block_id;
                self.add_statement(Statement::Assign(result_local, Rvalue::Use(inner_op)));
                self.set_terminator(Terminator::Goto {
                    target: merge_block_id,
                });

                self.current_block = err_block_id;
                self.visit_stmt(&block.node);
                self.add_statement(Statement::Assign(
                    result_local,
                    Rvalue::Use(Operand::Constant(Literal::Null)),
                ));
                self.set_terminator(Terminator::Goto {
                    target: merge_block_id,
                });

                self.current_block = merge_block_id;
                Operand::Copy(result_local)
            }
            HirExpr::Block { stmts, value } => {
                self.enter_scope();
                for s in stmts {
                    self.visit_stmt(&s.node);
                }
                let val_op = self.visit_expr(&value.node);
                self.exit_scope();
                val_op
            }
            HirExpr::If {
                condition,
                then_expr,
                else_expr,
            } => {
                let cond_op = self.visit_expr(&condition.node);
                let result_local = self.add_local(Type::Named("Any".to_string(), Vec::new()), None);
                let then_block_id = self.new_block();
                let else_block_id = self.new_block();
                let merge_block_id = self.new_block();

                self.set_terminator(Terminator::If {
                    cond: cond_op,
                    then_target: then_block_id,
                    else_target: else_block_id,
                });

                self.current_block = then_block_id;
                let then_val = self.visit_expr(&then_expr.node);
                self.add_statement(Statement::Assign(result_local, Rvalue::Use(then_val)));
                self.set_terminator(Terminator::Goto {
                    target: merge_block_id,
                });

                self.current_block = else_block_id;
                let else_val = self.visit_expr(&else_expr.node);
                self.add_statement(Statement::Assign(result_local, Rvalue::Use(else_val)));
                self.set_terminator(Terminator::Goto {
                    target: merge_block_id,
                });

                self.current_block = merge_block_id;
                Operand::Copy(result_local)
            }
            HirExpr::This => {
                if let Some(local) = self.lookup_local("this") {
                    Operand::Copy(local)
                } else {
                    Operand::Copy(Local(0))
                }
            }
            HirExpr::Super => {
                if let Some(local) = self.lookup_local("this") {
                    Operand::Copy(local)
                } else {
                    Operand::Copy(Local(0))
                }
            }
            HirExpr::Index(array, index) => {
                let array_op = self.visit_expr(&array.node);
                let index_op = self.visit_expr(&index.node);
                let elem_ty = match self.infer_operand_type(&array_op) {
                    Type::Array(inner) => *inner,
                    Type::Map(_, val_ty) => *val_ty,
                    _ => Type::Named("Any".to_string(), Vec::new()),
                };
                let local = self.add_local(elem_ty, None);
                self.add_statement(Statement::Assign(
                    local,
                    Rvalue::Index(array_op, index_op),
                ));
                Operand::Copy(local)
            }
            HirExpr::IndexAssign(array, index, value) => {
                let array_op = self.visit_expr(&array.node);
                let index_op = self.visit_expr(&index.node);
                let val_op = self.visit_expr(&value.node);

                let local = self.add_local(self.infer_operand_type(&val_op), None);
                self.add_statement(Statement::Assign(
                    local,
                    Rvalue::IndexAssign(array_op, index_op, val_op),
                ));
                Operand::Copy(local)
            }
        }
    }

    fn collect_free_hir_vars_stmt(
        stmt: &HirStmt,
        bound: &mut std::collections::HashSet<String>,
        out: &mut Vec<String>,
    ) {
        match stmt {
            HirStmt::Expr(e) => Self::collect_free_hir_vars_expr(&e.node, bound, out),
            HirStmt::VarDecl {
                name, initializer, ..
            } => {
                if let Some(init) = initializer {
                    Self::collect_free_hir_vars_expr(&init.node, bound, out);
                }
                bound.insert(name.clone());
            }
            HirStmt::Block(stmts) => {
                let mut inner = bound.clone();
                for s in stmts {
                    Self::collect_free_hir_vars_stmt(&s.node, &mut inner, out);
                }
            }
            HirStmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                Self::collect_free_hir_vars_expr(&condition.node, bound, out);
                Self::collect_free_hir_vars_stmt(&then_branch.node, bound, out);
                if let Some(eb) = else_branch {
                    Self::collect_free_hir_vars_stmt(&eb.node, bound, out);
                }
            }
            HirStmt::While { condition, body } => {
                Self::collect_free_hir_vars_expr(&condition.node, bound, out);
                Self::collect_free_hir_vars_stmt(&body.node, bound, out);
            }
            HirStmt::Return(Some(e)) => Self::collect_free_hir_vars_expr(&e.node, bound, out),
            HirStmt::Return(None) => {}
        }
    }

    fn collect_free_hir_vars_expr(
        expr: &HirExpr,
        bound: &std::collections::HashSet<String>,
        out: &mut Vec<String>,
    ) {
        match expr {
            HirExpr::Identifier(name) => {
                if !bound.contains(name) && !out.contains(name) {
                    out.push(name.clone());
                }
            }
            HirExpr::Binary(l, _, r) => {
                Self::collect_free_hir_vars_expr(&l.node, bound, out);
                Self::collect_free_hir_vars_expr(&r.node, bound, out);
            }
            HirExpr::Call(callee, args) => {
                Self::collect_free_hir_vars_expr(&callee.node, bound, out);
                for a in args {
                    Self::collect_free_hir_vars_expr(&a.node, bound, out);
                }
            }
            HirExpr::PropertyAccess(o, _)
            | HirExpr::Length(o)
            | HirExpr::Try(o)
            | HirExpr::Await(o) => {
                Self::collect_free_hir_vars_expr(&o.node, bound, out);
            }
            HirExpr::PropertyAssign(o, _, v) => {
                Self::collect_free_hir_vars_expr(&o.node, bound, out);
                Self::collect_free_hir_vars_expr(&v.node, bound, out);
            }
            HirExpr::New(_, args) | HirExpr::Array(args) => {
                for a in args {
                    Self::collect_free_hir_vars_expr(&a.node, bound, out);
                }
            }
            HirExpr::Index(a, i) => {
                Self::collect_free_hir_vars_expr(&a.node, bound, out);
                Self::collect_free_hir_vars_expr(&i.node, bound, out);
            }
            HirExpr::IndexAssign(a, i, v) => {
                Self::collect_free_hir_vars_expr(&a.node, bound, out);
                Self::collect_free_hir_vars_expr(&i.node, bound, out);
                Self::collect_free_hir_vars_expr(&v.node, bound, out);
            }
            HirExpr::Map(pairs) => {
                for (k, v) in pairs {
                    Self::collect_free_hir_vars_expr(&k.node, bound, out);
                    Self::collect_free_hir_vars_expr(&v.node, bound, out);
                }
            }
            HirExpr::UnwrapOrElse(e, s) => {
                Self::collect_free_hir_vars_expr(&e.node, bound, out);
                let mut inner = bound.clone();
                Self::collect_free_hir_vars_stmt(&s.node, &mut inner, out);
            }
            HirExpr::Match(t, arms) => {
                Self::collect_free_hir_vars_expr(&t.node, bound, out);
                for (pat, arm) in arms {
                    let mut inner = bound.clone();
                    if let ast::MatchPattern::Identifier(id) = pat {
                        inner.insert(id.clone());
                    }
                    Self::collect_free_hir_vars_expr(&arm.node, &inner, out);
                }
            }
            HirExpr::Block { stmts, value } => {
                let mut inner = bound.clone();
                for s in stmts {
                    Self::collect_free_hir_vars_stmt(&s.node, &mut inner, out);
                }
                Self::collect_free_hir_vars_expr(&value.node, &inner, out);
            }
            HirExpr::If {
                condition,
                then_expr,
                else_expr,
            } => {
                Self::collect_free_hir_vars_expr(&condition.node, bound, out);
                Self::collect_free_hir_vars_expr(&then_expr.node, bound, out);
                Self::collect_free_hir_vars_expr(&else_expr.node, bound, out);
            }
            HirExpr::Lambda { params, body, .. } => {
                let mut inner = bound.clone();
                for p in params {
                    inner.insert(p.name.clone());
                }
                Self::collect_free_hir_vars_stmt(&body.node, &mut inner, out);
            }
            HirExpr::Literal(_) | HirExpr::This | HirExpr::Super => {}
        }
    }

    // --- Helpers ---

    fn add_local(&mut self, ty: Type, name: Option<String>) -> Local {
        let func = self.current_func.as_mut().unwrap();
        let idx = func.locals.len();
        func.locals.push(LocalDecl {
            ty,
            name,
            is_mut: true,
        });
        Local(idx)
    }

    fn add_statement(&mut self, stmt: Statement) {
        let func = self.current_func.as_mut().unwrap();
        let stmt_idx = func.basic_blocks[self.current_block].statements.len();
        func.basic_blocks[self.current_block].statements.push(stmt);
        func.spans
            .insert((self.current_block, stmt_idx), self.current_line);
    }

    fn set_terminator(&mut self, term: Terminator) {
        let func = self.current_func.as_mut().unwrap();
        if matches!(
            func.basic_blocks[self.current_block].terminator,
            Terminator::Unreachable
        ) {
            func.basic_blocks[self.current_block].terminator = term;
        }
    }

    fn new_block(&mut self) -> usize {
        let func = self.current_func.as_mut().unwrap();
        let id = func.basic_blocks.len();
        func.basic_blocks.push(BasicBlock {
            id,
            phis: Vec::new(),
            statements: Vec::new(),
            terminator: Terminator::Unreachable,
        });
        id
    }
}
