use crate::chunk::Chunk;
use crate::opcode::OpCode;
use ast::{BinaryOp, Expr, Literal, Program, Spanned, Stmt};
use hir::{HirDecl, HirExpr, HirProgram, HirStmt};
use interpreter::value::Value;
use std::collections::{HashMap, HashSet};

pub struct Local {
    name: String,
    depth: usize,
}

pub struct CompiledProgram {
    pub main_chunk: Chunk,
    pub method_chunks: Vec<Chunk>,
}

pub struct BytecodeCompiler {
    pub chunk: Chunk,
    pub method_chunks: Vec<Chunk>,
    locals: Vec<Local>,
    captures: Vec<String>,
    scope_depth: usize,
    current_class_fields: HashSet<String>,
    current_class_methods: HashSet<String>,
}

impl Default for BytecodeCompiler {
    fn default() -> Self {
        Self::new()
    }
}

impl BytecodeCompiler {
    pub fn new() -> Self {
        Self {
            chunk: Chunk::new(),
            method_chunks: Vec::new(),
            locals: Vec::new(),
            captures: Vec::new(),
            scope_depth: 0,
            current_class_fields: HashSet::new(),
            current_class_methods: HashSet::new(),
        }
    }

    fn begin_scope(&mut self) {
        self.scope_depth += 1;
    }

    fn end_scope(&mut self) {
        self.scope_depth -= 1;
        while let Some(local) = self.locals.last() {
            if local.depth > self.scope_depth {
                self.chunk.write(OpCode::OpPop, 1);
                self.locals.pop();
            } else {
                break;
            }
        }
    }

    fn resolve_local(&self, name: &str) -> Option<usize> {
        for (i, local) in self.locals.iter().enumerate().rev() {
            if local.name == name {
                return Some(i);
            }
        }
        None
    }

    fn resolve_capture(&self, name: &str) -> Option<usize> {
        self.captures.iter().position(|c| c == name)
    }

    fn collect_free_hir_vars_stmt(
        stmt: &HirStmt,
        bound: &mut HashSet<String>,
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
                let mut inner_bound = bound.clone();
                for s in stmts {
                    Self::collect_free_hir_vars_stmt(&s.node, &mut inner_bound, out);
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
        bound: &HashSet<String>,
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
            HirExpr::PropertyAccess(o, _) | HirExpr::Length(o) | HirExpr::Try(o) | HirExpr::Await(o) => {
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
            HirExpr::This | HirExpr::Super => {
                if !bound.contains("this") && !out.iter().any(|v| v == "this") {
                    out.push("this".to_string());
                }
            }
            HirExpr::Literal(_) => {}
        }
    }

    pub fn compile(self, program: &Program) -> Result<CompiledProgram, String> {
        let hir_program = hir::lower_ast(program);
        self.compile_hir(&hir_program)
    }

    pub fn compile_hir(mut self, hir: &HirProgram) -> Result<CompiledProgram, String> {
        // Pre-index class fields and methods for inheritance-aware resolution inside methods
        let mut class_map: HashMap<String, (&Option<String>, Vec<String>, Vec<String>)> =
            HashMap::new();
        for decl in &hir.declarations {
            if let HirDecl::Class {
                name,
                extends_class,
                fields,
                primary_constructor,
                methods,
                ..
            } = &decl.node
            {
                let mut fnames: Vec<String> =
                    primary_constructor.iter().map(|p| p.name.clone()).collect();
                for f in fields {
                    if !fnames.contains(&f.name) {
                        fnames.push(f.name.clone());
                    }
                }
                let mnames: Vec<String> = methods.iter().map(|m| m.name.clone()).collect();
                class_map.insert(name.clone(), (extends_class, fnames, mnames));
            }
        }

        let collect_class_members = |cls_name: &str| -> (HashSet<String>, HashSet<String>) {
            let mut all_fields = HashSet::new();
            let mut all_methods = HashSet::new();
            let mut cur = Some(cls_name.to_string());
            let mut visited = HashSet::new();
            while let Some(c) = cur {
                if !visited.insert(c.clone()) {
                    break;
                }
                if let Some((parent, fnames, mnames)) = class_map.get(&c) {
                    for f in fnames {
                        all_fields.insert(f.clone());
                    }
                    for m in mnames {
                        all_methods.insert(m.clone());
                    }
                    cur = (*parent).clone();
                } else {
                    break;
                }
            }
            (all_fields, all_methods)
        };

        let mut has_main_func = false;

        for decl in &hir.declarations {
            if let HirDecl::Class {
                name,
                extends_class,
                fields,
                primary_constructor,
                methods,
                ..
            } = &decl.node
            {
                let name_idx = self.chunk.add_constant(Value::String(name.clone()));
                self.chunk.write(OpCode::OpClass(name_idx), 1);

                if let Some(parent) = extends_class {
                    let parent_idx = self.chunk.add_constant(Value::String(parent.clone()));
                    self.chunk.write(OpCode::OpInherit(parent_idx), 1);
                }

                let (cls_fields, cls_methods) = collect_class_members(name);

                // Synthesize primary constructor initializer `__init__` when fields or ctor params exist
                if !primary_constructor.is_empty() || !fields.is_empty() {
                    let mut init_compiler = BytecodeCompiler::new();
                    init_compiler.begin_scope();
                    init_compiler.locals.push(Local {
                        name: "this".to_string(),
                        depth: init_compiler.scope_depth,
                    });
                    for param in primary_constructor {
                        init_compiler.locals.push(Local {
                            name: param.name.clone(),
                            depth: init_compiler.scope_depth,
                        });
                    }
                    // Initialize body fields to Null if not covered by primary_constructor
                    let ctor_names: HashSet<&str> =
                        primary_constructor.iter().map(|p| p.name.as_str()).collect();
                    for field in fields {
                        if !ctor_names.contains(field.name.as_str()) {
                            init_compiler.chunk.write(OpCode::OpGetLocal(0), 1);
                            let null_idx = init_compiler.chunk.add_constant(Value::Null);
                            init_compiler.chunk.write(OpCode::OpConstant(null_idx), 1);
                            let f_idx = init_compiler
                                .chunk
                                .add_constant(Value::String(field.name.clone()));
                            init_compiler.chunk.write(OpCode::OpSetProperty(f_idx), 1);
                            init_compiler.chunk.write(OpCode::OpPop, 1);
                        }
                    }
                    // Assign primary constructor params to instance fields
                    for (i, param) in primary_constructor.iter().enumerate() {
                        init_compiler.chunk.write(OpCode::OpGetLocal(0), 1);
                        init_compiler.chunk.write(OpCode::OpGetLocal(i + 1), 1);
                        let f_idx = init_compiler
                            .chunk
                            .add_constant(Value::String(param.name.clone()));
                        init_compiler.chunk.write(OpCode::OpSetProperty(f_idx), 1);
                        init_compiler.chunk.write(OpCode::OpPop, 1);
                    }
                    // Return `this` so OpConstruct leaves initialized instance on the stack
                    init_compiler.chunk.write(OpCode::OpGetLocal(0), 1);
                    init_compiler.chunk.write(OpCode::OpReturn, 1);
                    let init_prog = CompiledProgram {
                        main_chunk: init_compiler.chunk,
                        method_chunks: init_compiler.method_chunks,
                    };
                    let chunk_idx = self.method_chunks.len();
                    self.method_chunks.push(init_prog.main_chunk);
                    let init_name_idx = self.chunk.add_constant(Value::String("__init__".to_string()));
                    self.chunk.write(
                        OpCode::OpMethod(
                            init_name_idx,
                            chunk_idx,
                            primary_constructor.len() as u8,
                        ),
                        1,
                    );
                }

                for method in methods {
                    let mut method_compiler = BytecodeCompiler::new();
                    method_compiler.current_class_fields = cls_fields.clone();
                    method_compiler.current_class_methods = cls_methods.clone();
                    method_compiler.begin_scope();
                    // Add 'this' (implicit local 0)
                    method_compiler.locals.push(Local {
                        name: "this".to_string(),
                        depth: method_compiler.scope_depth,
                    });

                    for param in &method.params {
                        method_compiler.locals.push(Local {
                            name: param.name.clone(),
                            depth: method_compiler.scope_depth,
                        });
                    }

                    if let HirStmt::Block(stmts) = &method.body.node {
                        for stmt in stmts {
                            method_compiler.compile_hir_stmt(stmt)?;
                        }
                    } else {
                        method_compiler.compile_hir_stmt(&method.body)?;
                    }
                    method_compiler.end_scope();
                    let method_prog = method_compiler.compile_finish();
                    let chunk_idx = self.merge_sub_program(method_prog);

                    let meth_name_idx = self.chunk.add_constant(Value::String(method.name.clone()));
                    let op = if method.is_async {
                        OpCode::OpMethodAsync(meth_name_idx, chunk_idx, method.params.len() as u8)
                    } else {
                        OpCode::OpMethod(meth_name_idx, chunk_idx, method.params.len() as u8)
                    };
                    self.chunk.write(op, 1);
                }

                self.chunk.write(OpCode::OpPop, 1); // Pop class object after attaching methods
            } else if let HirDecl::Function(method, _) = &decl.node {
                if method.name == "main" {
                    has_main_func = true;
                }
                let mut method_compiler = BytecodeCompiler::new();
                method_compiler.begin_scope();

                for param in &method.params {
                    method_compiler.locals.push(Local {
                        name: param.name.clone(),
                        depth: method_compiler.scope_depth,
                    });
                }

                if let HirStmt::Block(stmts) = &method.body.node {
                    for stmt in stmts {
                        method_compiler.compile_hir_stmt(stmt)?;
                    }
                } else {
                    method_compiler.compile_hir_stmt(&method.body)?;
                }
                method_compiler.end_scope();
                let method_prog = method_compiler.compile_finish();
                let chunk_idx = self.merge_sub_program(method_prog);

                let meth_name_idx = self.chunk.add_constant(Value::String(method.name.clone()));
                let op = if method.is_async {
                    OpCode::OpFunctionAsync(meth_name_idx, chunk_idx, method.params.len() as u8)
                } else {
                    OpCode::OpFunction(meth_name_idx, chunk_idx, method.params.len() as u8)
                };
                self.chunk.write(op, 1);
            } else if let HirDecl::VarDecl {
                name, initializer, ..
            } = &decl.node
            {
                if let Some(init) = initializer {
                    self.compile_hir_expr(init)?;
                } else {
                    let null_idx = self.chunk.add_constant(Value::Null);
                    self.chunk.write(OpCode::OpConstant(null_idx), 1);
                }
                let name_idx = self.chunk.add_constant(Value::String(name.clone()));
                self.chunk.write(OpCode::OpSetGlobal(name_idx), 1);
                self.chunk.write(OpCode::OpPop, 1);
            }
        }

        let mut has_test_runner = false;
        for decl in &hir.declarations {
            if let HirDecl::Class { name, .. } = &decl.node {
                if name == "__TestRunner" {
                    has_test_runner = true;
                    break;
                }
            }
        }

        if has_main_func {
            let main_name_idx = self.chunk.add_constant(Value::String("main".to_string()));
            self.chunk.write(OpCode::OpCall(main_name_idx, 0), 1);
            self.chunk.write(OpCode::OpPop, 1);
        } else if has_test_runner {
            let main_name_idx = self
                .chunk
                .add_constant(Value::String("__TestRunner".to_string()));
            self.chunk.write(OpCode::OpConstruct(main_name_idx, 0), 1);
            let run_name_idx = self.chunk.add_constant(Value::String("run".to_string()));
            self.chunk.write(OpCode::OpInvoke(run_name_idx, 0), 1);
            self.chunk.write(OpCode::OpPop, 1);
        } else {
            let main_name_idx = self.chunk.add_constant(Value::String("Main".to_string()));
            self.chunk.write(OpCode::OpConstruct(main_name_idx, 0), 1);
            let run_name_idx = self.chunk.add_constant(Value::String("run".to_string()));
            self.chunk.write(OpCode::OpInvoke(run_name_idx, 0), 1);
            self.chunk.write(OpCode::OpPop, 1);
        }

        Ok(self.compile_finish())
    }

    pub fn compile_hir_stmt(&mut self, stmt: &Spanned<HirStmt>) -> Result<(), String> {
        match &stmt.node {
            HirStmt::Expr(expr) => {
                self.compile_hir_expr(expr)?;
                self.chunk.write(OpCode::OpPop, 1);
            }
            HirStmt::VarDecl {
                name, initializer, ..
            } => {
                if let Some(init) = initializer {
                    self.compile_hir_expr(init)?;
                } else {
                    let idx = self.chunk.add_constant(Value::Null);
                    self.chunk.write(OpCode::OpConstant(idx), 1);
                }
                self.locals.push(Local {
                    name: name.clone(),
                    depth: self.scope_depth,
                });
            }
            HirStmt::Block(stmts) => {
                self.begin_scope();
                for s in stmts {
                    self.compile_hir_stmt(s)?;
                }
                self.end_scope();
            }
            HirStmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.compile_hir_expr(condition)?;
                let then_jump = self.chunk.code.len();
                self.chunk.write(OpCode::OpJumpIfFalse(0), 1);
                self.chunk.write(OpCode::OpPop, 1);

                self.compile_hir_stmt(then_branch)?;

                let else_jump = self.chunk.code.len();
                self.chunk.write(OpCode::OpJump(0), 1);

                self.chunk.patch_jump(then_jump, self.chunk.code.len());
                self.chunk.write(OpCode::OpPop, 1);

                if let Some(else_b) = else_branch {
                    self.compile_hir_stmt(else_b)?;
                }

                self.chunk.patch_jump(else_jump, self.chunk.code.len());
            }
            HirStmt::While { condition, body } => {
                let loop_start = self.chunk.code.len();
                self.compile_hir_expr(condition)?;

                let exit_jump = self.chunk.code.len();
                self.chunk.write(OpCode::OpJumpIfFalse(0), 1);
                self.chunk.write(OpCode::OpPop, 1);

                self.compile_hir_stmt(body)?;
                self.chunk.write(OpCode::OpJump(loop_start), 1);

                self.chunk.patch_jump(exit_jump, self.chunk.code.len());
                self.chunk.write(OpCode::OpPop, 1);
            }
            HirStmt::Return(expr) => {
                if let Some(e) = expr {
                    self.compile_hir_expr(e)?;
                } else {
                    let idx = self.chunk.add_constant(Value::Null);
                    self.chunk.write(OpCode::OpConstant(idx), 1);
                }
                self.chunk.write(OpCode::OpReturn, 1);
            }
        }
        Ok(())
    }

    pub fn compile_hir_expr(&mut self, expr: &Spanned<HirExpr>) -> Result<(), String> {
        let line = 1;
        match &expr.node {
            HirExpr::Literal(lit) => {
                let val = match lit {
                    Literal::Integer(i) => Value::Integer(*i),
                    Literal::Float(f) => Value::Float(*f),
                    Literal::String(s) => Value::String(s.clone()),
                    Literal::Boolean(b) => Value::Boolean(*b),
                    Literal::Null => Value::Null,
                };
                let idx = self.chunk.add_constant(val);
                self.chunk.write(OpCode::OpConstant(idx), line);
            }
            HirExpr::Identifier(name) => {
                if let Some(local_idx) = self.resolve_local(name) {
                    self.chunk.write(OpCode::OpGetLocal(local_idx), line);
                } else if let Some(cap_idx) = self.resolve_capture(name) {
                    self.chunk.write(OpCode::OpGetCapture(cap_idx), line);
                } else if self.current_class_fields.contains(name) {
                    if let Some(this_idx) = self.resolve_local("this") {
                        self.chunk.write(OpCode::OpGetLocal(this_idx), line);
                        let prop_idx = self.chunk.add_constant(Value::String(name.clone()));
                        self.chunk.write(OpCode::OpGetProperty(prop_idx), line);
                    } else {
                        let idx = self.chunk.add_constant(Value::String(name.clone()));
                        self.chunk.write(OpCode::OpGetGlobal(idx), line);
                    }
                } else {
                    let idx = self.chunk.add_constant(Value::String(name.clone()));
                    self.chunk.write(OpCode::OpGetGlobal(idx), line);
                }
            }
            HirExpr::Binary(left, op, right) => {
                if let BinaryOp::Assign = op {
                    if let HirExpr::Identifier(name) = &left.node {
                        if let Some(local_idx) = self.resolve_local(name) {
                            self.compile_hir_expr(right)?;
                            self.chunk.write(OpCode::OpSetLocal(local_idx), line);
                        } else if self.current_class_fields.contains(name) {
                            if let Some(this_idx) = self.resolve_local("this") {
                                self.chunk.write(OpCode::OpGetLocal(this_idx), line);
                                self.compile_hir_expr(right)?;
                                let prop_idx = self.chunk.add_constant(Value::String(name.clone()));
                                self.chunk.write(OpCode::OpSetProperty(prop_idx), line);
                            } else {
                                self.compile_hir_expr(right)?;
                                let idx = self.chunk.add_constant(Value::String(name.clone()));
                                self.chunk.write(OpCode::OpSetGlobal(idx), line);
                            }
                        } else {
                            self.compile_hir_expr(right)?;
                            let idx = self.chunk.add_constant(Value::String(name.clone()));
                            self.chunk.write(OpCode::OpSetGlobal(idx), line);
                        }
                        return Ok(());
                    } else {
                        return Err("Invalid assignment target".into());
                    }
                }

                self.compile_hir_expr(left)?;
                self.compile_hir_expr(right)?;
                match op {
                    BinaryOp::Add => self.chunk.write(OpCode::OpAdd, line),
                    BinaryOp::Sub => self.chunk.write(OpCode::OpSubtract, line),
                    BinaryOp::Mul => self.chunk.write(OpCode::OpMultiply, line),
                    BinaryOp::Div => self.chunk.write(OpCode::OpDivide, line),
                    BinaryOp::Eq => self.chunk.write(OpCode::OpEqual, line),
                    BinaryOp::NotEq => self.chunk.write(OpCode::OpNotEqual, line),
                    BinaryOp::Less => self.chunk.write(OpCode::OpLess, line),
                    BinaryOp::Greater => self.chunk.write(OpCode::OpGreater, line),
                    BinaryOp::LessEq => self.chunk.write(OpCode::OpLessEqual, line),
                    BinaryOp::GreaterEq => self.chunk.write(OpCode::OpGreaterEqual, line),
                    BinaryOp::And | BinaryOp::Or => {
                        return Err("Logical ops require HIR lowering".into());
                    }
                    BinaryOp::Assign => unreachable!(),
                }
            }
            HirExpr::Call(target, args) => {
                if let HirExpr::Identifier(id) = &target.node {
                    if id == "print" {
                        if let Some(arg) = args.first() {
                            self.compile_hir_expr(arg)?;
                            self.chunk.write(OpCode::OpPrint, line);
                        }
                    } else if id == "error" {
                        if let Some(arg) = args.first() {
                            self.compile_hir_expr(arg)?;
                            self.chunk.write(OpCode::OpError, line);
                        }
                    } else if self.resolve_local(id).is_some() || self.resolve_capture(id).is_some() {
                        if let Some(local_idx) = self.resolve_local(id) {
                            self.chunk.write(OpCode::OpGetLocal(local_idx), line);
                        } else if let Some(cap_idx) = self.resolve_capture(id) {
                            self.chunk.write(OpCode::OpGetCapture(cap_idx), line);
                        }
                        for arg in args {
                            self.compile_hir_expr(arg)?;
                        }
                        self.chunk.write(OpCode::OpCallValue(args.len() as u8), line);
                    } else if self.current_class_methods.contains(id) {
                        if let Some(this_idx) = self.resolve_local("this") {
                            self.chunk.write(OpCode::OpGetLocal(this_idx), line);
                            for arg in args {
                                self.compile_hir_expr(arg)?;
                            }
                            let name_idx = self.chunk.add_constant(Value::String(id.clone()));
                            self.chunk
                                .write(OpCode::OpInvoke(name_idx, args.len() as u8), line);
                        } else {
                            for arg in args {
                                self.compile_hir_expr(arg)?;
                            }
                            let name_idx = self.chunk.add_constant(Value::String(id.clone()));
                            self.chunk
                                .write(OpCode::OpCall(name_idx, args.len() as u8), line);
                        }
                    } else {
                        for arg in args {
                            self.compile_hir_expr(arg)?;
                        }
                        let name_idx = self.chunk.add_constant(Value::String(id.clone()));
                        self.chunk
                            .write(OpCode::OpCall(name_idx, args.len() as u8), line);
                    }
                } else if let HirExpr::PropertyAccess(obj, method_name) = &target.node {
                    self.compile_hir_expr(obj)?;
                    for arg in args {
                        self.compile_hir_expr(arg)?;
                    }
                    let name_idx = self.chunk.add_constant(Value::String(method_name.clone()));
                    self.chunk
                        .write(OpCode::OpInvoke(name_idx, args.len() as u8), line);
                } else {
                    self.compile_hir_expr(target)?;
                    for arg in args {
                        self.compile_hir_expr(arg)?;
                    }
                    self.chunk.write(OpCode::OpCallValue(args.len() as u8), line);
                }
            }
            HirExpr::New(class_name, args) => {
                for arg in args {
                    self.compile_hir_expr(arg)?;
                }
                let name_idx = self.chunk.add_constant(Value::String(class_name.clone()));
                self.chunk
                    .write(OpCode::OpConstruct(name_idx, args.len() as u8), line);
            }
            HirExpr::Array(items) => {
                for item in items {
                    self.compile_hir_expr(item)?;
                }
                self.chunk.write(OpCode::OpArray(items.len()), line);
            }
            HirExpr::Map(pairs) => {
                for (key, value) in pairs {
                    self.compile_hir_expr(key)?;
                    self.compile_hir_expr(value)?;
                }
                self.chunk.write(OpCode::OpMap(pairs.len()), line);
            }
            HirExpr::Index(array, index) => {
                self.compile_hir_expr(array)?;
                self.compile_hir_expr(index)?;
                self.chunk.write(OpCode::OpIndex, line);
            }
            HirExpr::IndexAssign(array, index, value) => {
                self.compile_hir_expr(array)?;
                self.compile_hir_expr(index)?;
                self.compile_hir_expr(value)?;
                self.chunk.write(OpCode::OpIndexSet, line);
            }
            HirExpr::Length(inner) => {
                self.compile_hir_expr(inner)?;
                self.chunk.write(OpCode::OpLength, line);
            }
            HirExpr::Try(inner) => {
                self.compile_hir_expr(inner)?;
                self.chunk.write(OpCode::OpTry, line);
            }
            HirExpr::UnwrapOrElse(inner, block) => {
                self.compile_hir_expr(inner)?;
                let ok_jump = self.chunk.code.len();
                self.chunk.write(OpCode::OpJumpIfOk(0), line);
                self.chunk.write(OpCode::OpPop, line);

                self.compile_hir_stmt(block)?;

                self.chunk.patch_jump(ok_jump, self.chunk.code.len());
            }
            HirExpr::This | HirExpr::Super => {
                if let Some(local_idx) = self.resolve_local("this") {
                    self.chunk.write(OpCode::OpGetLocal(local_idx), line);
                } else if let Some(cap_idx) = self.resolve_capture("this") {
                    self.chunk.write(OpCode::OpGetCapture(cap_idx), line);
                } else {
                    return Err("Cannot use 'this'/'super' outside of a class".into());
                }
            }
            HirExpr::Await(inner) => {
                self.compile_hir_expr(inner)?;
                self.chunk.write(OpCode::OpAwait, line);
            }
            HirExpr::Lambda { params, body, .. } => {
                let mut bound = HashSet::new();
                for p in params {
                    bound.insert(p.name.clone());
                }
                let mut free_vars = Vec::new();
                Self::collect_free_hir_vars_stmt(&body.node, &mut bound, &mut free_vars);

                let mut captured_names = Vec::new();
                for var in free_vars {
                    if let Some(local_idx) = self.resolve_local(&var) {
                        self.chunk.write(OpCode::OpGetLocal(local_idx), line);
                        captured_names.push(var);
                    } else if let Some(cap_idx) = self.resolve_capture(&var) {
                        self.chunk.write(OpCode::OpGetCapture(cap_idx), line);
                        captured_names.push(var);
                    }
                }

                let mut lambda_compiler = BytecodeCompiler::new();
                lambda_compiler.captures = captured_names.clone();
                lambda_compiler.begin_scope();
                lambda_compiler.locals.push(Local {
                    name: "__closure".to_string(),
                    depth: lambda_compiler.scope_depth,
                });
                for param in params {
                    lambda_compiler.locals.push(Local {
                        name: param.name.clone(),
                        depth: lambda_compiler.scope_depth,
                    });
                }
                if let HirStmt::Block(stmts) = &body.node {
                    for s in stmts {
                        lambda_compiler.compile_hir_stmt(s)?;
                    }
                } else {
                    lambda_compiler.compile_hir_stmt(body)?;
                }
                lambda_compiler.end_scope();
                let lambda_prog = lambda_compiler.compile_finish();
                let chunk_idx = self.merge_sub_program(lambda_prog);

                self.chunk.write(
                    OpCode::OpClosure(
                        chunk_idx,
                        params.len() as u8,
                        captured_names.len() as u8,
                    ),
                    line,
                );
            }
            HirExpr::PropertyAccess(obj, prop_name) => {
                self.compile_hir_expr(obj)?;
                let name_idx = self.chunk.add_constant(Value::String(prop_name.clone()));
                self.chunk.write(OpCode::OpGetProperty(name_idx), line);
            }
            HirExpr::PropertyAssign(obj, prop_name, value) => {
                self.compile_hir_expr(obj)?;
                self.compile_hir_expr(value)?;
                let name_idx = self.chunk.add_constant(Value::String(prop_name.clone()));
                self.chunk.write(OpCode::OpSetProperty(name_idx), line);
            }
            HirExpr::Block { stmts, value } => {
                self.begin_scope();
                for s in stmts {
                    self.compile_hir_stmt(s)?;
                }
                self.compile_hir_expr(value)?;
                // Preserve value across end_scope pops if any locals were pushed
                if let Some(local) = self.locals.last() {
                    if local.depth > self.scope_depth - 1 {
                        // Store result into the first local of this block and pop remaining
                        let first_slot = self
                            .locals
                            .iter()
                            .position(|l| l.depth == self.scope_depth)
                            .unwrap();
                        self.chunk.write(OpCode::OpSetLocal(first_slot), line);
                        self.chunk.write(OpCode::OpPop, line);
                        // Pop locals after first_slot
                        while self.locals.len() > first_slot + 1 {
                            self.chunk.write(OpCode::OpPop, line);
                            self.locals.pop();
                        }
                        // Pop first_slot's local record WITHOUT emitting OpPop (it holds the result)
                        self.locals.pop();
                        self.scope_depth -= 1;
                        return Ok(());
                    }
                }
                self.end_scope();
            }
            HirExpr::If {
                condition,
                then_expr,
                else_expr,
            } => {
                self.compile_hir_expr(condition)?;
                let then_jump = self.chunk.code.len();
                self.chunk.write(OpCode::OpJumpIfFalse(0), line);
                self.chunk.write(OpCode::OpPop, line);

                self.compile_hir_expr(then_expr)?;
                let else_jump = self.chunk.code.len();
                self.chunk.write(OpCode::OpJump(0), line);

                self.chunk.patch_jump(then_jump, self.chunk.code.len());
                self.chunk.write(OpCode::OpPop, line);

                self.compile_hir_expr(else_expr)?;
                self.chunk.patch_jump(else_jump, self.chunk.code.len());
            }
            HirExpr::Match(target, arms) => {
                self.compile_hir_expr(target)?;

                let mut jump_ends = Vec::new();

                for (pat, arm_expr) in arms {
                    match pat {
                        ast::MatchPattern::CatchAll => {
                            self.chunk.write(OpCode::OpPop, line);
                            self.compile_hir_expr(arm_expr)?;
                            let end_jump = self.chunk.code.len();
                            self.chunk.write(OpCode::OpJump(0), line);
                            jump_ends.push(end_jump);
                        }
                        ast::MatchPattern::Identifier(id) => {
                            self.begin_scope();
                            let id_slot = self.locals.len();
                            self.locals.push(Local {
                                name: id.clone(),
                                depth: self.scope_depth,
                            });
                            self.compile_hir_expr(arm_expr)?;
                            // Store arm result into id_slot, pop duplicate top, remove binding without extra pop
                            self.chunk.write(OpCode::OpSetLocal(id_slot), line);
                            self.chunk.write(OpCode::OpPop, line);
                            self.locals.pop();
                            self.scope_depth -= 1;

                            let end_jump = self.chunk.code.len();
                            self.chunk.write(OpCode::OpJump(0), line);
                            jump_ends.push(end_jump);
                        }
                        ast::MatchPattern::Literal(lit) => {
                            self.chunk.write(OpCode::OpDuplicate, line);
                            let val = match lit {
                                Literal::Integer(i) => Value::Integer(*i),
                                Literal::Float(f) => Value::Float(*f),
                                Literal::String(s) => Value::String(s.clone()),
                                Literal::Boolean(b) => Value::Boolean(*b),
                                Literal::Null => Value::Null,
                            };
                            let idx = self.chunk.add_constant(val);
                            self.chunk.write(OpCode::OpConstant(idx), line);
                            self.chunk.write(OpCode::OpEqual, line);

                            let next_arm_jump = self.chunk.code.len();
                            self.chunk.write(OpCode::OpJumpIfFalse(0), line);

                            self.chunk.write(OpCode::OpPop, line);
                            self.chunk.write(OpCode::OpPop, line);

                            self.compile_hir_expr(arm_expr)?;

                            let end_jump = self.chunk.code.len();
                            self.chunk.write(OpCode::OpJump(0), line);
                            jump_ends.push(end_jump);

                            self.chunk.patch_jump(next_arm_jump, self.chunk.code.len());
                            self.chunk.write(OpCode::OpPop, line);
                        }
                    }
                }

                let end_idx = self.chunk.code.len();
                for j in jump_ends {
                    self.chunk.patch_jump(j, end_idx);
                }
            }
        }
        Ok(())
    }

    // Legacy direct-AST entry points preserved for direct unit tests (e.g. vm_tests.rs)
    pub fn compile_stmt(&mut self, stmt: &Spanned<Stmt>) -> Result<(), String> {
        match &stmt.node {
            Stmt::Expr(expr) => {
                self.compile_expr(expr)?;
                self.chunk.write(OpCode::OpPop, 1);
            }
            Stmt::VarDecl {
                name, initializer, ..
            } => {
                if let Some(init) = initializer {
                    self.compile_expr(init)?;
                } else {
                    let idx = self.chunk.add_constant(Value::Null);
                    self.chunk.write(OpCode::OpConstant(idx), 1);
                }
                self.locals.push(Local {
                    name: name.clone(),
                    depth: self.scope_depth,
                });
            }
            Stmt::Block(stmts) => {
                self.begin_scope();
                for s in stmts {
                    self.compile_stmt(s)?;
                }
                self.end_scope();
            }
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.compile_expr(condition)?;
                let then_jump = self.chunk.code.len();
                self.chunk.write(OpCode::OpJumpIfFalse(0), 1);
                self.chunk.write(OpCode::OpPop, 1);

                self.compile_stmt(then_branch)?;

                let else_jump = self.chunk.code.len();
                self.chunk.write(OpCode::OpJump(0), 1);

                self.chunk.patch_jump(then_jump, self.chunk.code.len());
                self.chunk.write(OpCode::OpPop, 1);

                if let Some(else_b) = else_branch {
                    self.compile_stmt(else_b)?;
                }

                self.chunk.patch_jump(else_jump, self.chunk.code.len());
            }
            Stmt::While { condition, body } => {
                let loop_start = self.chunk.code.len();
                self.compile_expr(condition)?;

                let exit_jump = self.chunk.code.len();
                self.chunk.write(OpCode::OpJumpIfFalse(0), 1);
                self.chunk.write(OpCode::OpPop, 1);

                self.compile_stmt(body)?;
                self.chunk.write(OpCode::OpJump(loop_start), 1);

                self.chunk.patch_jump(exit_jump, self.chunk.code.len());
                self.chunk.write(OpCode::OpPop, 1);
            }
            Stmt::ForRange {
                item_name,
                start,
                end,
                body,
            } => {
                self.begin_scope();
                self.compile_expr(start)?;
                self.locals.push(Local {
                    name: item_name.clone(),
                    depth: self.scope_depth,
                });
                self.compile_expr(end)?;
                self.locals.push(Local {
                    name: "__end".to_string(),
                    depth: self.scope_depth,
                });

                let loop_start = self.chunk.code.len();
                let item_idx = self.resolve_local(item_name).unwrap();
                self.chunk.write(OpCode::OpGetLocal(item_idx), 1);
                let end_idx = self.resolve_local("__end").unwrap();
                self.chunk.write(OpCode::OpGetLocal(end_idx), 1);
                self.chunk.write(OpCode::OpLess, 1);

                let exit_jump = self.chunk.code.len();
                self.chunk.write(OpCode::OpJumpIfFalse(0), 1);
                self.chunk.write(OpCode::OpPop, 1);

                self.compile_stmt(body)?;

                self.chunk.write(OpCode::OpGetLocal(item_idx), 1);
                let one_idx = self.chunk.add_constant(Value::Integer(1));
                self.chunk.write(OpCode::OpConstant(one_idx), 1);
                self.chunk.write(OpCode::OpAdd, 1);
                self.chunk.write(OpCode::OpSetLocal(item_idx), 1);
                self.chunk.write(OpCode::OpPop, 1);

                self.chunk.write(OpCode::OpJump(loop_start), 1);
                self.chunk.patch_jump(exit_jump, self.chunk.code.len());
                self.chunk.write(OpCode::OpPop, 1);
                self.end_scope();
            }
            Stmt::ForIn {
                item_name,
                iterable,
                body,
            } => {
                self.begin_scope();
                self.compile_expr(iterable)?;
                self.locals.push(Local {
                    name: "__iterable".to_string(),
                    depth: self.scope_depth,
                });
                let zero_idx = self.chunk.add_constant(Value::Integer(0));
                self.chunk.write(OpCode::OpConstant(zero_idx), 1);
                self.locals.push(Local {
                    name: "__index".to_string(),
                    depth: self.scope_depth,
                });
                let null_idx = self.chunk.add_constant(Value::Null);
                self.chunk.write(OpCode::OpConstant(null_idx), 1);
                self.locals.push(Local {
                    name: item_name.clone(),
                    depth: self.scope_depth,
                });

                let loop_start = self.chunk.code.len();
                let index_idx = self.resolve_local("__index").unwrap();
                self.chunk.write(OpCode::OpGetLocal(index_idx), 1);
                let iterable_idx = self.resolve_local("__iterable").unwrap();
                self.chunk.write(OpCode::OpGetLocal(iterable_idx), 1);
                self.chunk.write(OpCode::OpLength, 1);
                self.chunk.write(OpCode::OpLess, 1);

                let exit_jump = self.chunk.code.len();
                self.chunk.write(OpCode::OpJumpIfFalse(0), 1);
                self.chunk.write(OpCode::OpPop, 1);

                self.chunk.write(OpCode::OpGetLocal(iterable_idx), 1);
                self.chunk.write(OpCode::OpGetLocal(index_idx), 1);
                self.chunk.write(OpCode::OpIndex, 1);
                let item_idx = self.resolve_local(item_name).unwrap();
                self.chunk.write(OpCode::OpSetLocal(item_idx), 1);
                self.chunk.write(OpCode::OpPop, 1);

                self.compile_stmt(body)?;

                self.chunk.write(OpCode::OpGetLocal(index_idx), 1);
                let one_idx = self.chunk.add_constant(Value::Integer(1));
                self.chunk.write(OpCode::OpConstant(one_idx), 1);
                self.chunk.write(OpCode::OpAdd, 1);
                self.chunk.write(OpCode::OpSetLocal(index_idx), 1);
                self.chunk.write(OpCode::OpPop, 1);

                self.chunk.write(OpCode::OpJump(loop_start), 1);
                self.chunk.patch_jump(exit_jump, self.chunk.code.len());
                self.chunk.write(OpCode::OpPop, 1);
                self.end_scope();
            }
            Stmt::Return(expr) => {
                if let Some(e) = expr {
                    self.compile_expr(e)?;
                } else {
                    let idx = self.chunk.add_constant(Value::Null);
                    self.chunk.write(OpCode::OpConstant(idx), 1);
                }
                self.chunk.write(OpCode::OpReturn, 1);
            }
        }
        Ok(())
    }

    pub fn compile_expr(&mut self, expr: &Spanned<Expr>) -> Result<(), String> {
        let line = 1;
        match &expr.node {
            Expr::Literal(lit) => {
                let val = match lit {
                    Literal::Integer(i) => Value::Integer(*i),
                    Literal::Float(f) => Value::Float(*f),
                    Literal::String(s) => Value::String(s.clone()),
                    Literal::Boolean(b) => Value::Boolean(*b),
                    Literal::Null => Value::Null,
                };
                let idx = self.chunk.add_constant(val);
                self.chunk.write(OpCode::OpConstant(idx), line);
            }
            Expr::Identifier(name) => {
                if let Some(local_idx) = self.resolve_local(name) {
                    self.chunk.write(OpCode::OpGetLocal(local_idx), line);
                } else {
                    let idx = self.chunk.add_constant(Value::String(name.clone()));
                    self.chunk.write(OpCode::OpGetGlobal(idx), line);
                }
            }
            Expr::Binary(left, op, right) => {
                if let BinaryOp::Assign = op {
                    if let Expr::Identifier(name) = &left.node {
                        self.compile_expr(right)?;
                        if let Some(local_idx) = self.resolve_local(name) {
                            self.chunk.write(OpCode::OpSetLocal(local_idx), line);
                        } else {
                            let idx = self.chunk.add_constant(Value::String(name.clone()));
                            self.chunk.write(OpCode::OpSetGlobal(idx), line);
                        }
                        return Ok(());
                    } else {
                        return Err("Invalid assignment target".into());
                    }
                }
                self.compile_expr(left)?;
                self.compile_expr(right)?;
                match op {
                    BinaryOp::Add => self.chunk.write(OpCode::OpAdd, line),
                    BinaryOp::Sub => self.chunk.write(OpCode::OpSubtract, line),
                    BinaryOp::Mul => self.chunk.write(OpCode::OpMultiply, line),
                    BinaryOp::Div => self.chunk.write(OpCode::OpDivide, line),
                    BinaryOp::Eq => self.chunk.write(OpCode::OpEqual, line),
                    BinaryOp::NotEq => self.chunk.write(OpCode::OpNotEqual, line),
                    BinaryOp::Less => self.chunk.write(OpCode::OpLess, line),
                    BinaryOp::Greater => self.chunk.write(OpCode::OpGreater, line),
                    BinaryOp::LessEq => self.chunk.write(OpCode::OpLessEqual, line),
                    BinaryOp::GreaterEq => self.chunk.write(OpCode::OpGreaterEqual, line),
                    BinaryOp::And | BinaryOp::Or => {
                        return Err("Logical ops require HIR lowering".into());
                    }
                    BinaryOp::Assign => unreachable!(),
                }
            }
            Expr::Call(target, _, args) => {
                if let Expr::Identifier(id) = &target.node {
                    if id == "print" {
                        if let Some(arg) = args.first() {
                            self.compile_expr(arg)?;
                            self.chunk.write(OpCode::OpPrint, line);
                        }
                    } else if id == "error" {
                        if let Some(arg) = args.first() {
                            self.compile_expr(arg)?;
                            self.chunk.write(OpCode::OpError, line);
                        }
                    } else {
                        for arg in args {
                            self.compile_expr(arg)?;
                        }
                        let name_idx = self.chunk.add_constant(Value::String(id.clone()));
                        self.chunk
                            .write(OpCode::OpCall(name_idx, args.len() as u8), line);
                    }
                } else if let Expr::PropertyAccess(obj, method_name) = &target.node {
                    self.compile_expr(obj)?;
                    for arg in args {
                        self.compile_expr(arg)?;
                    }
                    let name_idx = self.chunk.add_constant(Value::String(method_name.clone()));
                    self.chunk
                        .write(OpCode::OpInvoke(name_idx, args.len() as u8), line);
                }
            }
            Expr::New(class_name, _, args) => {
                for arg in args {
                    self.compile_expr(arg)?;
                }
                let name_idx = self.chunk.add_constant(Value::String(class_name.clone()));
                self.chunk
                    .write(OpCode::OpConstruct(name_idx, args.len() as u8), line);
            }
            Expr::Array(items) => {
                for item in items {
                    self.compile_expr(item)?;
                }
                self.chunk.write(OpCode::OpArray(items.len()), line);
            }
            Expr::Map(pairs) => {
                for (key, value) in pairs {
                    self.compile_expr(key)?;
                    self.compile_expr(value)?;
                }
                self.chunk.write(OpCode::OpMap(pairs.len()), line);
            }
            Expr::Index(array, index) => {
                self.compile_expr(array)?;
                self.compile_expr(index)?;
                self.chunk.write(OpCode::OpIndex, line);
            }
            Expr::IndexAssign(array, index, value) => {
                self.compile_expr(array)?;
                self.compile_expr(index)?;
                self.compile_expr(value)?;
                self.chunk.write(OpCode::OpIndexSet, line);
            }
            Expr::Try(inner) => {
                self.compile_expr(inner)?;
                self.chunk.write(OpCode::OpTry, line);
            }
            Expr::UnwrapOrElse(inner, block) => {
                self.compile_expr(inner)?;
                let ok_jump = self.chunk.code.len();
                self.chunk.write(OpCode::OpJumpIfOk(0), line);
                self.chunk.write(OpCode::OpPop, line);
                self.compile_stmt(block)?;
                self.chunk.patch_jump(ok_jump, self.chunk.code.len());
            }
            Expr::This | Expr::Super => {
                if let Some(local_idx) = self.resolve_local("this") {
                    self.chunk.write(OpCode::OpGetLocal(local_idx), line);
                } else {
                    return Err("Cannot use 'this' outside of a class".into());
                }
            }
            Expr::Await(inner) => {
                self.compile_expr(inner)?;
                self.chunk.write(OpCode::OpAwait, line);
            }
            Expr::Unary(_, _) | Expr::Lambda { .. } => {
                return Err("Unary/Lambda expressions require compile() via HIR".into());
            }
            Expr::PropertyAccess(obj, method_name) => {
                self.compile_expr(obj)?;
                let name_idx = self.chunk.add_constant(Value::String(method_name.clone()));
                self.chunk.write(OpCode::OpGetProperty(name_idx), line);
            }
            Expr::SafePropertyAccess(obj, prop_name) => {
                self.compile_expr(obj)?;
                self.chunk.write(OpCode::OpDuplicate, line);
                let null_idx = self.chunk.add_constant(Value::Null);
                self.chunk.write(OpCode::OpConstant(null_idx), line);
                self.chunk.write(OpCode::OpEqual, line);
                let not_null_jump = self.chunk.code.len();
                self.chunk.write(OpCode::OpJumpIfFalse(0), line);
                // Is null: pop bool and obj, push null
                self.chunk.write(OpCode::OpPop, line);
                self.chunk.write(OpCode::OpPop, line);
                self.chunk.write(OpCode::OpConstant(null_idx), line);
                let end_jump = self.chunk.code.len();
                self.chunk.write(OpCode::OpJump(0), line);
                // Not null: pop bool, get property
                self.chunk.patch_jump(not_null_jump, self.chunk.code.len());
                self.chunk.write(OpCode::OpPop, line);
                let name_idx = self.chunk.add_constant(Value::String(prop_name.clone()));
                self.chunk.write(OpCode::OpGetProperty(name_idx), line);
                self.chunk.patch_jump(end_jump, self.chunk.code.len());
            }
            Expr::NullCoalesce(lhs, rhs) => {
                self.compile_expr(lhs)?;
                self.chunk.write(OpCode::OpDuplicate, line);
                let null_idx = self.chunk.add_constant(Value::Null);
                self.chunk.write(OpCode::OpConstant(null_idx), line);
                self.chunk.write(OpCode::OpNotEqual, line);
                let use_lhs_jump = self.chunk.code.len();
                self.chunk.write(OpCode::OpJumpIfFalse(0), line);
                // Non-null: pop bool, keep lhs
                self.chunk.write(OpCode::OpPop, line);
                let end_jump = self.chunk.code.len();
                self.chunk.write(OpCode::OpJump(0), line);
                // Is null: pop bool & lhs, evaluate rhs
                self.chunk.patch_jump(use_lhs_jump, self.chunk.code.len());
                self.chunk.write(OpCode::OpPop, line);
                self.chunk.write(OpCode::OpPop, line);
                self.compile_expr(rhs)?;
                self.chunk.patch_jump(end_jump, self.chunk.code.len());
            }
            Expr::PropertyAssign(obj, method_name, value) => {
                self.compile_expr(obj)?;
                self.compile_expr(value)?;
                let name_idx = self.chunk.add_constant(Value::String(method_name.clone()));
                self.chunk.write(OpCode::OpSetProperty(name_idx), line);
            }
            Expr::Match(target, arms) => {
                self.compile_expr(target)?;
                let mut jump_ends = Vec::new();
                for (pat, arm_expr) in arms {
                    match pat {
                        ast::MatchPattern::CatchAll => {
                            self.chunk.write(OpCode::OpPop, line);
                            self.compile_expr(arm_expr)?;
                            let end_jump = self.chunk.code.len();
                            self.chunk.write(OpCode::OpJump(0), line);
                            jump_ends.push(end_jump);
                        }
                        ast::MatchPattern::Identifier(id) => {
                            self.begin_scope();
                            let id_slot = self.locals.len();
                            self.locals.push(Local {
                                name: id.clone(),
                                depth: self.scope_depth,
                            });
                            self.compile_expr(arm_expr)?;
                            self.chunk.write(OpCode::OpSetLocal(id_slot), line);
                            self.chunk.write(OpCode::OpPop, line);
                            self.locals.pop();
                            self.scope_depth -= 1;

                            let end_jump = self.chunk.code.len();
                            self.chunk.write(OpCode::OpJump(0), line);
                            jump_ends.push(end_jump);
                        }
                        ast::MatchPattern::Literal(lit) => {
                            self.chunk.write(OpCode::OpDuplicate, line);
                            let val = match lit {
                                Literal::Integer(i) => Value::Integer(*i),
                                Literal::Float(f) => Value::Float(*f),
                                Literal::String(s) => Value::String(s.clone()),
                                Literal::Boolean(b) => Value::Boolean(*b),
                                Literal::Null => Value::Null,
                            };
                            let idx = self.chunk.add_constant(val);
                            self.chunk.write(OpCode::OpConstant(idx), line);
                            self.chunk.write(OpCode::OpEqual, line);

                            let next_arm_jump = self.chunk.code.len();
                            self.chunk.write(OpCode::OpJumpIfFalse(0), line);
                            self.chunk.write(OpCode::OpPop, line);
                            self.chunk.write(OpCode::OpPop, line);

                            self.compile_expr(arm_expr)?;

                            let end_jump = self.chunk.code.len();
                            self.chunk.write(OpCode::OpJump(0), line);
                            jump_ends.push(end_jump);

                            self.chunk.patch_jump(next_arm_jump, self.chunk.code.len());
                            self.chunk.write(OpCode::OpPop, line);
                        }
                    }
                }
                let end_idx = self.chunk.code.len();
                for j in jump_ends {
                    self.chunk.patch_jump(j, end_idx);
                }
            }
        }
        Ok(())
    }

    fn merge_sub_program(&mut self, mut sub: CompiledProgram) -> usize {
        let main_idx = self.method_chunks.len();
        let sub_offset = main_idx + 1;
        for op in &mut sub.main_chunk.code {
            if let OpCode::OpClosure(idx, _, _) = op {
                *idx += sub_offset;
            }
        }
        for sub_chunk in &mut sub.method_chunks {
            for op in &mut sub_chunk.code {
                if let OpCode::OpClosure(idx, _, _) = op {
                    *idx += sub_offset;
                }
            }
        }
        self.method_chunks.push(sub.main_chunk);
        self.method_chunks.extend(sub.method_chunks);
        main_idx
    }

    pub fn compile_finish(mut self) -> CompiledProgram {
        let null_idx = self.chunk.add_constant(Value::Null);
        self.chunk.write(OpCode::OpConstant(null_idx), 1);
        self.chunk.write(OpCode::OpReturn, 1);
        CompiledProgram {
            main_chunk: self.chunk,
            method_chunks: self.method_chunks,
        }
    }
}
