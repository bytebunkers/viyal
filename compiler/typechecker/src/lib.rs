pub mod env;
pub mod error;

use ast::*;
use env::TypeEnv;
use error::TypeError;

pub struct TypeChecker {
    pub env: TypeEnv,
    pub current_return_type: Option<Type>,
    pub current_class_name: Option<String>,
}

impl TypeChecker {
    pub fn new() -> Self {
        Self {
            env: TypeEnv::new(),
            current_return_type: None,
            current_class_name: None,
        }
    }

    pub fn check_program(&mut self, program: &Program) -> Result<(), TypeError> {
        // ── Pre-pass: register all TypeAlias declarations first ───────────────
        // Class fields, function parameters, and return types may all reference
        // type aliases, so we resolve them before the main declaration pass.
        for decl in &program.declarations {
            if let Decl::TypeAlias {
                name, target_type, ..
            } = &decl.node
            {
                let resolved = self.env.resolve_type(target_type);
                self.env.type_aliases.insert(name.clone(), resolved);
            }
        }

        // ── Declaration Pass: register class and function signatures ──────────
        for decl in &program.declarations {
            if let Decl::Class {
                name,
                type_params,
                extends_class,
                implements_interfaces,
                fields,
                primary_constructor,
                methods,
                is_exported: _,
            } = &decl.node
            {
                let mut field_map = std::collections::HashMap::new();
                for param in primary_constructor {
                    field_map.insert(param.name.clone(), self.env.resolve_type(&param.param_type));
                }
                for field in fields {
                    field_map.insert(field.name.clone(), self.env.resolve_type(&field.field_type));
                }
                let ctor_params = primary_constructor
                    .iter()
                    .map(|p| self.env.resolve_type(&p.param_type))
                    .collect();

                let mut method_map = std::collections::HashMap::new();
                for method in methods {
                    let sig = env::MethodSignature {
                        type_params: method.type_params.clone(),
                        params: method
                            .params
                            .iter()
                            .map(|p| self.env.resolve_type(&p.param_type))
                            .collect(),
                        return_type: method.return_type.as_ref().map(|t| {
                            let resolved = self.env.resolve_type(t);
                            if method.is_async {
                                Type::Named("Future".to_string(), vec![resolved])
                            } else {
                                resolved
                            }
                        }),
                    };
                    method_map.insert(method.name.clone(), sig);
                }
                let class_sig = env::ClassSignature {
                    type_params: type_params.clone(),
                    extends: extends_class.clone(),
                    implements: implements_interfaces.clone(),
                    fields: field_map,
                    primary_constructor: ctor_params,
                    methods: method_map,
                };
                self.env.classes.insert(name.clone(), class_sig);
            } else if let Decl::Function(method, _) = &decl.node {
                let sig = env::MethodSignature {
                    type_params: method.type_params.clone(),
                    params: method
                        .params
                        .iter()
                        .map(|p| self.env.resolve_type(&p.param_type))
                        .collect(),
                    return_type: method.return_type.as_ref().map(|t| {
                        let resolved = self.env.resolve_type(t);
                        if method.is_async {
                            Type::Named("Future".to_string(), vec![resolved])
                        } else {
                            resolved
                        }
                    }),
                };
                self.env.functions.insert(method.name.clone(), sig);
            }
        }

        // ── Verification Pass ─────────────────────────────────────────────────
        for decl in &program.declarations {
            self.check_decl(&decl.node)?;
        }
        Ok(())
    }

    fn types_match(&self, expected: &Type, found: &Type) -> bool {
        if expected == found {
            return true;
        }
        if found == &Type::Named("null".to_string(), Vec::new()) {
            return true;
        }
        if found == &Type::Named("Any".to_string(), Vec::new())
            || expected == &Type::Named("Any".to_string(), Vec::new())
        {
            return true;
        }
        if let Type::Nullable(inner) = expected {
            if self.types_match(inner, found) {
                return true;
            }
        }
        if let (Type::Named(exp_name, exp_args), Type::Named(fnd_name, fnd_args)) = (expected, found)
        {
            if exp_args.is_empty() && fnd_args.is_empty() {
                fn norm(s: &str) -> &str {
                    match s {
                        "string" => "String",
                        "int" => "Int",
                        "float" => "Float",
                        "bool" => "Bool",
                        other => other,
                    }
                }
                if norm(exp_name) == norm(fnd_name)
                    || self.env.is_subclass_of(fnd_name, exp_name)
                {
                    return true;
                }
            }
        }
        if let Type::Named(name, _) = expected {
            if name.len() == 1 && name.chars().next().unwrap().is_uppercase() {
                return true;
            }
        }
        if let Type::Named(name, _) = found {
            if name.len() == 1 && name.chars().next().unwrap().is_uppercase() {
                return true;
            }
        }
        false
    }

    fn check_decl(&mut self, decl: &Decl) -> Result<(), TypeError> {
        match decl {
            Decl::Class {
                name,
                extends_class,
                implements_interfaces,
                fields,
                methods,
                primary_constructor,
                type_params,
                ..
            } => {
                // Validate inheritance hierarchy
                if let Some(parent) = extends_class {
                    if !self.env.classes.contains_key(parent) {
                        return Err(TypeError {
                            message: format!("Superclass '{}' not found", parent),
                            expected: None,
                            found: None,
                            span: 0..0,
                        });
                    }
                    // Detect inheritance cycles
                    let mut cur = Some(parent.clone());
                    let mut seen = std::collections::HashSet::new();
                    seen.insert(name.clone());
                    while let Some(c) = cur {
                        if !seen.insert(c.clone()) {
                            return Err(TypeError {
                                message: format!("Cyclic inheritance detected involving '{}'", c),
                                expected: None,
                                found: None,
                                span: 0..0,
                            });
                        }
                        cur = self.env.classes.get(&c).and_then(|s| s.extends.clone());
                    }
                }

                // Validate implemented interfaces (if declared as classes/interfaces in env)
                for iface in implements_interfaces {
                    if let Some(iface_sig) = self.env.classes.get(iface).cloned() {
                        for (m_name, m_sig) in &iface_sig.methods {
                            match self.env.lookup_class_method(name, m_name) {
                                Some(impl_sig) => {
                                    if impl_sig.params.len() != m_sig.params.len() {
                                        return Err(TypeError {
                                            message: format!(
                                                "Method '{}' in '{}' does not match interface '{}' parameter count",
                                                m_name, name, iface
                                            ),
                                            expected: None,
                                            found: None,
                                            span: 0..0,
                                        });
                                    }
                                }
                                None => {
                                    return Err(TypeError {
                                        message: format!(
                                            "Class '{}' must implement method '{}' from '{}'",
                                            name, m_name, iface
                                        ),
                                        expected: None,
                                        found: None,
                                        span: 0..0,
                                    });
                                }
                            }
                        }
                    } else {
                        return Err(TypeError {
                            message: format!("Interface '{}' not found", iface),
                            expected: None,
                            found: None,
                            span: 0..0,
                        });
                    }
                }

                let prev_class = self.current_class_name.clone();
                self.current_class_name = Some(name.clone());
                for method in methods {
                    self.env.enter_scope();

                    let prev_return = self.current_return_type.clone();
                    self.current_return_type = method
                        .return_type
                        .as_ref()
                        .map(|t| self.env.resolve_type(t));

                    for type_param in type_params {
                        self.env.type_aliases.insert(
                            type_param.clone(),
                            Type::Named("Any".to_string(), Vec::new()),
                        );
                    }
                    for type_param in &method.type_params {
                        self.env.type_aliases.insert(
                            type_param.clone(),
                            Type::Named("Any".to_string(), Vec::new()),
                        );
                    }

                    // Add inherited fields, primary constructor params, and body fields to scope
                    let mut inherited_fields = Vec::new();
                    let mut parent_opt = extends_class.clone();
                    let mut visited_parents = std::collections::HashSet::new();
                    while let Some(p_name) = parent_opt {
                        if !visited_parents.insert(p_name.clone()) {
                            break;
                        }
                        if let Some(p_sig) = self.env.classes.get(&p_name) {
                            for (f_name, f_ty) in &p_sig.fields {
                                inherited_fields.push((f_name.clone(), f_ty.clone()));
                            }
                            parent_opt = p_sig.extends.clone();
                        } else {
                            break;
                        }
                    }
                    for (f_name, f_ty) in inherited_fields {
                        self.env.define(f_name, f_ty, true);
                    }
                    for field in fields {
                        self.env.define(
                            field.name.clone(),
                            self.env.resolve_type(&field.field_type),
                            !field.is_final,
                        );
                    }
                    for param in primary_constructor {
                        self.env.define(
                            param.name.clone(),
                            self.env.resolve_type(&param.param_type),
                            false,
                        );
                    }

                    // Add method parameters to scope
                    for param in &method.params {
                        self.env.define(
                            param.name.clone(),
                            self.env.resolve_type(&param.param_type),
                            false,
                        );
                    }

                    self.check_stmt(&method.body)?;

                    self.current_return_type = prev_return;
                    self.env.exit_scope();
                }
                self.current_class_name = prev_class;
            }
            Decl::Function(method, _) => {
                self.env.enter_scope();
                let prev_return = self.current_return_type.clone();
                self.current_return_type = method.return_type.clone();
                for type_param in &method.type_params {
                    self.env.type_aliases.insert(
                        type_param.clone(),
                        Type::Named("Any".to_string(), Vec::new()),
                    );
                }
                for param in &method.params {
                    self.env
                        .define(param.name.clone(), param.param_type.clone(), false);
                }
                self.check_stmt(&method.body)?;
                self.current_return_type = prev_return;
                self.env.exit_scope();
            }
            Decl::VarDecl {
                is_final,
                type_annot,
                name,
                initializer,
                ..
            } => {
                let init_ty = if let Some(init) = initializer {
                    Some(self.check_expr(init)?)
                } else {
                    None
                };
                let var_ty = match (type_annot, init_ty) {
                    (Some(annot), Some(it)) => {
                        let resolved = self.env.resolve_type(annot);
                        if !self.types_match(&resolved, &it) {
                            return Err(TypeError {
                                message: format!(
                                    "Top-level variable '{}' type mismatch",
                                    name
                                ),
                                expected: Some(resolved),
                                found: Some(it),
                                span: initializer
                                    .as_ref()
                                    .map(|e| e.span.clone())
                                    .unwrap_or(0..0),
                            });
                        }
                        resolved
                    }
                    (Some(annot), None) => self.env.resolve_type(annot),
                    (None, Some(it)) => it,
                    (None, None) => Type::Named("Any".to_string(), Vec::new()),
                };
                self.env.define(name.clone(), var_ty, !*is_final);
            }
            Decl::TypeAlias { .. } => {
                // Already registered in check_program's pre-pass.
                // Nothing further to verify here for the MVP.
            }
            Decl::Import { .. } => {
                // To be implemented
            }
        }
        Ok(())
    }

    fn stmt_always_exits(stmt: &Stmt) -> bool {
        match stmt {
            Stmt::Return(_) => true,
            Stmt::Expr(expr) => matches!(
                &expr.node,
                Expr::Call(callee, _, _)
                    if matches!(&callee.node, Expr::Identifier(name) if name == "error")
            ),
            Stmt::Block(stmts) => stmts.iter().any(|s| Self::stmt_always_exits(&s.node)),
            Stmt::If {
                then_branch,
                else_branch: Some(else_branch),
                ..
            } => {
                Self::stmt_always_exits(&then_branch.node)
                    && Self::stmt_always_exits(&else_branch.node)
            }
            _ => false,
        }
    }

    fn check_stmt(&mut self, stmt: &Spanned<Stmt>) -> Result<(), TypeError> {
        match &stmt.node {
            Stmt::Expr(expr) => {
                self.check_expr(expr)?;
            }
            Stmt::Block(stmts) => {
                self.env.enter_scope();
                for s in stmts {
                    self.check_stmt(s)?;
                }
                self.env.exit_scope();
            }
            Stmt::VarDecl {
                is_final,
                type_annot,
                name,
                initializer,
                ..
            } => {
                let inferred_type = if let Some(init) = initializer {
                    self.check_expr(init)?
                } else {
                    Type::Named("void".to_string(), Vec::new())
                };

                let final_type = if let Some(annot) = type_annot {
                    let annot = self.env.resolve_type(annot);
                    if inferred_type != Type::Named("void".to_string(), Vec::new())
                        && annot != inferred_type
                    {
                        return Err(TypeError {
                            message: "Type mismatch in declaration".to_string(),
                            expected: Some(annot.clone()),
                            found: Some(inferred_type),
                            span: stmt.span.clone(),
                        });
                    }
                    annot
                } else {
                    inferred_type
                };

                self.env.define(name.clone(), final_type, !*is_final);
            }
            Stmt::Return(expr) => {
                let return_expr_type = if let Some(e) = expr {
                    self.check_expr(e)?
                } else {
                    Type::Named("void".to_string(), Vec::new())
                };

                let expected_type = self
                    .current_return_type
                    .clone()
                    .unwrap_or(Type::Named("void".to_string(), Vec::new()));

                let is_valid = if self.types_match(&expected_type, &return_expr_type) {
                    true
                } else {
                    match &expected_type {
                        Type::Result(inner) => {
                            if return_expr_type == **inner
                                || return_expr_type == Type::Named("Error".to_string(), Vec::new())
                            {
                                true
                            } else {
                                false
                            }
                        }
                        Type::Option(inner) => {
                            if return_expr_type == **inner {
                                true
                            } else {
                                false
                            }
                        }
                        _ => false,
                    }
                };

                if !is_valid {
                    return Err(TypeError {
                        message: "Return type mismatch".to_string(),
                        expected: Some(expected_type),
                        found: Some(return_expr_type),
                        span: stmt.span.clone(),
                    });
                }
            }
            Stmt::While { condition, body } => {
                let cond_ty = self.check_expr(condition)?;
                if cond_ty != Type::Named("bool".to_string(), Vec::new()) {
                    return Err(TypeError {
                        message: "While condition must be a boolean".to_string(),
                        expected: Some(Type::Named("bool".to_string(), Vec::new())),
                        found: Some(cond_ty),
                        span: condition.span.clone(),
                    });
                }
                self.check_stmt(body)?;
            }
            Stmt::ForIn {
                item_name,
                iterable,
                body,
            } => {
                let iter_ty = self.check_expr(iterable)?;
                let item_ty = match iter_ty {
                    Type::Array(inner) => *inner,
                    Type::Named(n, _) if n == "String" => {
                        Type::Named("String".to_string(), Vec::new())
                    }
                    _ => Type::Named("Any".to_string(), Vec::new()), // Fallback for dynamic types
                };
                self.env.enter_scope();
                self.env.define(item_name.clone(), item_ty, true);
                self.check_stmt(body)?;
                self.env.exit_scope();
            }
            Stmt::ForRange {
                item_name,
                start,
                end,
                body,
            } => {
                let start_ty = self.check_expr(start)?;
                let end_ty = self.check_expr(end)?;
                if start_ty != Type::Named("int".to_string(), Vec::new())
                    || end_ty != Type::Named("int".to_string(), Vec::new())
                {
                    return Err(TypeError {
                        message: "Range bounds must be integers".to_string(),
                        expected: Some(Type::Named("int".to_string(), Vec::new())),
                        found: None,
                        span: start.span.start..end.span.end,
                    });
                }
                self.env.enter_scope();
                self.env.define(
                    item_name.clone(),
                    Type::Named("int".to_string(), Vec::new()),
                    true,
                );
                self.check_stmt(body)?;
                self.env.exit_scope();
            }
            _ => {}
        }
        Ok(())
    }

    fn check_expr(&mut self, expr: &Spanned<Expr>) -> Result<Type, TypeError> {
        match &expr.node {
            Expr::Literal(lit) => {
                let ty = match lit {
                    Literal::String(_) => "String",
                    Literal::Integer(_) => "int",
                    Literal::Float(_) => "double",
                    Literal::Boolean(_) => "bool",
                    Literal::Null => "null",
                };
                Ok(Type::Named(ty.to_string(), Vec::new()))
            }
            Expr::Identifier(name) => {
                if let Some(ty) = self.env.lookup(name) {
                    Ok(ty)
                } else {
                    // Temporarily allow 'print' and stdlib modules for MVP tests
                    if name == "print" || name == "assert" || name == "assertEq" {
                        return Ok(Type::Named("void".to_string(), Vec::new()));
                    }
                    if [
                        "math", "fs", "os", "time", "http", "json", "path", "process", "str",
                        "channel", "collections", "encoding", "log", "csv", "url", "crypto",
                        "bits", "text", "stats", "validate", "ini", "bytes",
                    ]
                    .contains(&name.as_str())
                    {
                        return Ok(Type::Named("Module".to_string(), Vec::new()));
                    }
                    Err(TypeError {
                        message: format!("Undefined variable '{}'", name),
                        expected: None,
                        found: None,
                        span: expr.span.clone(),
                    })
                }
            }
            Expr::Call(target, call_type_args, args) => {
                if let Expr::PropertyAccess(obj, method_name) = &target.node {
                    let obj_type = self.check_expr(obj)?;
                    if let Type::Named(class_name, obj_type_args) = obj_type {
                        if class_name == "Module" || class_name == "Any" {
                            for arg in args {
                                self.check_expr(arg)?;
                            }
                            return Ok(Type::Named("Any".to_string(), Vec::new()));
                        }
                        let method_sig_opt = self.env.lookup_class_method(&class_name, method_name);

                        if let Some(method_sig) = method_sig_opt {
                            if args.len() != method_sig.params.len() {
                                return Err(TypeError {
                                    message: format!(
                                        "Method {} expects {} arguments, got {}",
                                        method_name,
                                        method_sig.params.len(),
                                        args.len()
                                    ),
                                    expected: None,
                                    found: None,
                                    span: expr.span.clone(),
                                });
                            }
                            let mut subst = std::collections::HashMap::new();
                            if let Some(cls_sig) = self.env.classes.get(&class_name) {
                                for (tp, targ) in cls_sig.type_params.iter().zip(obj_type_args.iter()) {
                                    subst.insert(tp.clone(), self.env.resolve_type(targ));
                                }
                            }
                            for (tp, targ) in method_sig.type_params.iter().zip(call_type_args.iter()) {
                                subst.insert(tp.clone(), self.env.resolve_type(targ));
                            }
                            for (i, arg) in args.iter().enumerate() {
                                let arg_type = self.check_expr(arg)?;
                                let expected_param = self.env.substitute_type(&method_sig.params[i], &subst);
                                if !self.types_match(&expected_param, &arg_type) {
                                    return Err(TypeError {
                                        message: format!("Argument {} type mismatch", i),
                                        expected: Some(expected_param),
                                        found: Some(arg_type),
                                        span: arg.span.clone(),
                                    });
                                }
                            }
                            let ret = method_sig
                                .return_type
                                .clone()
                                .unwrap_or(Type::Named("void".to_string(), Vec::new()));
                            return Ok(self.env.substitute_type(&ret, &subst));
                        } else {
                            return Err(TypeError {
                                message: format!(
                                    "Method {} not found in class {}",
                                    method_name, class_name
                                ),
                                expected: None,
                                found: None,
                                span: expr.span.clone(),
                            });
                        }
                    }
                } else if let Expr::Identifier(name) = &target.node {
                    if name == "error" {
                        let _ = self.check_expr(&args[0])?;
                        return Ok(Type::Named("Error".to_string(), Vec::new()));
                    }
                    if name == "print" {
                        let _ = self.check_expr(&args[0])?;
                        return Ok(Type::Named("void".to_string(), Vec::new()));
                    }
                    if name == "assert" {
                        if args.len() != 1 {
                            return Err(TypeError {
                                message: "assert expects 1 argument".to_string(),
                                expected: None,
                                found: None,
                                span: expr.span.clone(),
                            });
                        }
                        let _ = self.check_expr(&args[0])?;
                        return Ok(Type::Named("void".to_string(), Vec::new()));
                    }
                    if name == "assertEq" {
                        if args.len() != 2 {
                            return Err(TypeError {
                                message: "assertEq expects 2 arguments".to_string(),
                                expected: None,
                                found: None,
                                span: expr.span.clone(),
                            });
                        }
                        let _ = self.check_expr(&args[0])?;
                        let _ = self.check_expr(&args[1])?;
                        return Ok(Type::Named("void".to_string(), Vec::new()));
                    }
                    if let Some(method_sig) = self.env.functions.get(name).cloned() {
                        if args.len() != method_sig.params.len() {
                            return Err(TypeError {
                                message: format!(
                                    "Function {} expects {} arguments, got {}",
                                    name,
                                    method_sig.params.len(),
                                    args.len()
                                ),
                                expected: None,
                                found: None,
                                span: expr.span.clone(),
                            });
                        }
                        let mut subst = std::collections::HashMap::new();
                        for (tp, targ) in method_sig.type_params.iter().zip(call_type_args.iter()) {
                            subst.insert(tp.clone(), self.env.resolve_type(targ));
                        }
                        for (i, arg) in args.iter().enumerate() {
                            let arg_type = self.check_expr(arg)?;
                            let expected_param = self.env.substitute_type(&method_sig.params[i], &subst);
                            if !self.types_match(&expected_param, &arg_type) {
                                return Err(TypeError {
                                    message: format!("Argument {} type mismatch", i),
                                    expected: Some(expected_param),
                                    found: Some(arg_type),
                                    span: arg.span.clone(),
                                });
                            }
                        }
                        let ret = method_sig
                            .return_type
                            .unwrap_or(Type::Named("void".to_string(), Vec::new()));
                        return Ok(self.env.substitute_type(&ret, &subst));
                    }
                    if let Some(current_cls) = self.current_class_name.clone() {
                        if let Some(method_sig) = self.env.lookup_class_method(&current_cls, name) {
                            if args.len() != method_sig.params.len() {
                                return Err(TypeError {
                                    message: format!(
                                        "Method {} expects {} arguments, got {}",
                                        name,
                                        method_sig.params.len(),
                                        args.len()
                                    ),
                                    expected: None,
                                    found: None,
                                    span: expr.span.clone(),
                                });
                            }
                            for (i, arg) in args.iter().enumerate() {
                                let arg_type = self.check_expr(arg)?;
                                if !self.types_match(&method_sig.params[i], &arg_type) {
                                    return Err(TypeError {
                                        message: format!("Argument {} type mismatch", i),
                                        expected: Some(method_sig.params[i].clone()),
                                        found: Some(arg_type),
                                        span: arg.span.clone(),
                                    });
                                }
                            }
                            return Ok(method_sig
                                .return_type
                                .unwrap_or(Type::Named("void".to_string(), Vec::new())));
                        }
                    }
                }

                let target_type = self.check_expr(target)?;
                for arg in args {
                    self.check_expr(arg)?;
                }

                if target_type == Type::Named("Any".to_string(), Vec::new()) {
                    Ok(Type::Named("Any".to_string(), Vec::new()))
                } else if let Type::Function(param_tys, ret_ty) = target_type {
                    if args.len() != param_tys.len() {
                        return Err(TypeError {
                            message: format!(
                                "Closure expects {} arguments, got {}",
                                param_tys.len(),
                                args.len()
                            ),
                            expected: None,
                            found: None,
                            span: expr.span.clone(),
                        });
                    }
                    // Verify arg types against param_tys (already evaluated above, recheck or verify)
                    Ok(*ret_ty)
                } else {
                    Ok(Type::Named("void".to_string(), Vec::new()))
                }
            }
            Expr::Unary(op, inner) => {
                let inner_ty = self.check_expr(inner)?;
                match op {
                    UnaryOp::Not => {
                        if inner_ty != Type::Named("bool".to_string(), Vec::new())
                            && inner_ty != Type::Named("Any".to_string(), Vec::new())
                        {
                            return Err(TypeError {
                                message: "Unary '!' requires a bool operand".to_string(),
                                expected: Some(Type::Named("bool".to_string(), Vec::new())),
                                found: Some(inner_ty),
                                span: expr.span.clone(),
                            });
                        }
                        Ok(Type::Named("bool".to_string(), Vec::new()))
                    }
                    UnaryOp::Neg => Ok(inner_ty),
                }
            }
            Expr::Binary(left, op, right) => {
                let left_ty = self.check_expr(left)?;
                let right_ty = self.check_expr(right)?;

                if *op == BinaryOp::And || *op == BinaryOp::Or {
                    let bool_ty = Type::Named("bool".to_string(), Vec::new());
                    if !self.types_match(&bool_ty, &left_ty) || !self.types_match(&bool_ty, &right_ty) {
                        return Err(TypeError {
                            message: format!("Logical operation {:?} requires bool operands", op),
                            expected: Some(bool_ty),
                            found: Some(left_ty),
                            span: expr.span.clone(),
                        });
                    }
                    return Ok(bool_ty);
                }

                if *op == BinaryOp::Assign {
                    if let Expr::Identifier(ref name) = left.node {
                        if let Some((_, is_mut)) = self.env.lookup_full(name) {
                            if !is_mut {
                                return Err(TypeError {
                                    message: format!(
                                        "Cannot reassign immutable variable '{}'. Use 'mut {}' instead of 'var {}'.",
                                        name, name, name
                                    ),
                                    expected: None,
                                    found: None,
                                    span: left.span.clone(),
                                });
                            }
                        }
                    }
                }

                if !self.types_match(&left_ty, &right_ty) {
                    return Err(TypeError {
                        message: format!("Type mismatch in binary operation {:?}", op),
                        expected: Some(left_ty),
                        found: Some(right_ty),
                        span: expr.span.clone(),
                    });
                }

                match op {
                    BinaryOp::Eq
                    | BinaryOp::NotEq
                    | BinaryOp::Less
                    | BinaryOp::Greater
                    | BinaryOp::LessEq
                    | BinaryOp::GreaterEq
                    | BinaryOp::And
                    | BinaryOp::Or => Ok(Type::Named("bool".to_string(), Vec::new())),
                    _ => Ok(left_ty),
                }
            }
            Expr::New(class_name, type_args, args) => {
                let resolved_targs: Vec<Type> = type_args
                    .iter()
                    .map(|t| self.env.resolve_type(t))
                    .collect();

                if let Some(class_sig) = self.env.classes.get(class_name).cloned() {
                    if !class_sig.type_params.is_empty()
                        && !resolved_targs.is_empty()
                        && resolved_targs.len() != class_sig.type_params.len()
                    {
                        return Err(TypeError {
                            message: format!(
                                "Class '{}' expects {} type arguments, got {}",
                                class_name,
                                class_sig.type_params.len(),
                                resolved_targs.len()
                            ),
                            expected: None,
                            found: None,
                            span: expr.span.clone(),
                        });
                    }
                    let mut subst = std::collections::HashMap::new();
                    for (tp, targ) in class_sig.type_params.iter().zip(resolved_targs.iter()) {
                        subst.insert(tp.clone(), targ.clone());
                    }

                    if !class_sig.primary_constructor.is_empty() || !args.is_empty() {
                        if args.len() != class_sig.primary_constructor.len() {
                            return Err(TypeError {
                                message: format!(
                                    "Constructor for '{}' expects {} arguments, got {}",
                                    class_name,
                                    class_sig.primary_constructor.len(),
                                    args.len()
                                ),
                                expected: None,
                                found: None,
                                span: expr.span.clone(),
                            });
                        }
                        for (i, arg) in args.iter().enumerate() {
                            let arg_ty = self.check_expr(arg)?;
                            let expected = self
                                .env
                                .substitute_type(&class_sig.primary_constructor[i], &subst);
                            if !self.types_match(&expected, &arg_ty) {
                                return Err(TypeError {
                                    message: format!("Constructor argument {} type mismatch", i),
                                    expected: Some(expected),
                                    found: Some(arg_ty),
                                    span: arg.span.clone(),
                                });
                            }
                        }
                    }
                } else {
                    return Err(TypeError {
                        message: format!("Undefined class '{}'", class_name),
                        expected: None,
                        found: None,
                        span: expr.span.clone(),
                    });
                }
                Ok(Type::Named(class_name.clone(), resolved_targs))
            }
            Expr::PropertyAccess(target, field) => {
                let target_ty = self.check_expr(target)?;
                if let Type::Named(class_name, type_args) = target_ty {
                    if let Some(field_ty) = self.env.lookup_class_field(&class_name, field) {
                        let mut subst = std::collections::HashMap::new();
                        if let Some(cls_sig) = self.env.classes.get(&class_name) {
                            for (tp, targ) in cls_sig.type_params.iter().zip(type_args.iter()) {
                                subst.insert(tp.clone(), targ.clone());
                            }
                        }
                        return Ok(self.env.substitute_type(&field_ty, &subst));
                    }
                }
                Ok(Type::Named("Any".to_string(), Vec::new()))
            }
            Expr::SafePropertyAccess(target, field) => {
                let target_ty = self.check_expr(target)?;
                let inner_ty = match target_ty {
                    Type::Nullable(inner) => *inner,
                    other => other,
                };
                if let Type::Named(class_name, type_args) = inner_ty {
                    if let Some(field_ty) = self.env.lookup_class_field(&class_name, field) {
                        let mut subst = std::collections::HashMap::new();
                        if let Some(cls_sig) = self.env.classes.get(&class_name) {
                            for (tp, targ) in cls_sig.type_params.iter().zip(type_args.iter()) {
                                subst.insert(tp.clone(), targ.clone());
                            }
                        }
                        return Ok(Type::Nullable(Box::new(
                            self.env.substitute_type(&field_ty, &subst),
                        )));
                    }
                }
                Ok(Type::Nullable(Box::new(Type::Named(
                    "Any".to_string(),
                    Vec::new(),
                ))))
            }
            Expr::PropertyAssign(target, _field, value) => {
                if let Expr::Identifier(ref name) = target.node {
                    if let Some((_, is_mut)) = self.env.lookup_full(name) {
                        if !is_mut {
                            return Err(TypeError {
                                message: format!(
                                    "Cannot mutate property of immutable variable '{}'. Use 'mut {}' to allow mutation.",
                                    name, name
                                ),
                                expected: None,
                                found: None,
                                span: target.span.clone(),
                            });
                        }
                    }
                }
                let _target_ty = self.check_expr(target)?;
                let value_ty = self.check_expr(value)?;
                Ok(value_ty)
            }
            Expr::NullCoalesce(left, right) => {
                let _left_ty = self.check_expr(left)?;
                let right_ty = self.check_expr(right)?;
                Ok(right_ty)
            }
            Expr::Array(items) => {
                if items.is_empty() {
                    return Ok(Type::Array(Box::new(Type::Named(
                        "void".to_string(),
                        Vec::new(),
                    )))); // Default empty array type
                }
                let mut common_ty = None;
                for item in items {
                    let ty = self.check_expr(item)?;
                    if let Some(ref c_ty) = common_ty {
                        if ty != *c_ty && ty != Type::Named("null".to_string(), Vec::new()) {
                            return Err(TypeError {
                                message: "Array elements must have the same type".to_string(),
                                expected: Some(c_ty.clone()),
                                found: Some(ty),
                                span: expr.span.clone(),
                            });
                        }
                    } else {
                        common_ty = Some(ty);
                    }
                }
                let final_ty = common_ty.unwrap_or(Type::Named("void".to_string(), Vec::new()));
                Ok(Type::Array(Box::new(final_ty)))
            }
            Expr::Map(pairs) => {
                if pairs.is_empty() {
                    return Ok(Type::Map(
                        Box::new(Type::Named("void".to_string(), Vec::new())),
                        Box::new(Type::Named("void".to_string(), Vec::new())),
                    ));
                }
                let mut common_key_ty = None;
                let mut common_val_ty = None;
                for (k, v) in pairs {
                    let k_ty = self.check_expr(k)?;
                    let v_ty = self.check_expr(v)?;
                    if let Some(ref c_k) = common_key_ty {
                        if k_ty != *c_k && k_ty != Type::Named("null".to_string(), Vec::new()) {
                            return Err(TypeError {
                                message: "Map keys must have same type".to_string(),
                                expected: Some(c_k.clone()),
                                found: Some(k_ty),
                                span: k.span.clone(),
                            });
                        }
                    } else {
                        common_key_ty = Some(k_ty);
                    }

                    if let Some(ref c_v) = common_val_ty {
                        if v_ty != *c_v && v_ty != Type::Named("null".to_string(), Vec::new()) {
                            return Err(TypeError {
                                message: "Map values must have same type".to_string(),
                                expected: Some(c_v.clone()),
                                found: Some(v_ty),
                                span: v.span.clone(),
                            });
                        }
                    } else {
                        common_val_ty = Some(v_ty);
                    }
                }
                let final_key =
                    common_key_ty.unwrap_or(Type::Named("void".to_string(), Vec::new()));
                let final_val =
                    common_val_ty.unwrap_or(Type::Named("void".to_string(), Vec::new()));
                Ok(Type::Map(Box::new(final_key), Box::new(final_val)))
            }
            Expr::Index(collection, index) => {
                let coll_ty = self.check_expr(collection)?;
                let index_ty = self.check_expr(index)?;

                match coll_ty {
                    Type::Array(inner) => {
                        if index_ty != Type::Named("int".to_string(), Vec::new()) {
                            return Err(TypeError {
                                message: "Array index must be an int".to_string(),
                                expected: Some(Type::Named("int".to_string(), Vec::new())),
                                found: Some(index_ty),
                                span: index.span.clone(),
                            });
                        }
                        Ok(*inner)
                    }
                    Type::Map(key_ty, val_ty) => {
                        if index_ty != *key_ty
                            && index_ty != Type::Named("null".to_string(), Vec::new())
                        {
                            return Err(TypeError {
                                message: "Map key type mismatch".to_string(),
                                expected: Some(*key_ty),
                                found: Some(index_ty),
                                span: index.span.clone(),
                            });
                        }
                        Ok(*val_ty)
                    }
                    Type::Named(name, _) if name == "String" => {
                        if index_ty != Type::Named("int".to_string(), Vec::new()) {
                            return Err(TypeError {
                                message: "String index must be an int".to_string(),
                                expected: Some(Type::Named("int".to_string(), Vec::new())),
                                found: Some(index_ty),
                                span: index.span.clone(),
                            });
                        }
                        Ok(Type::Named("String".to_string(), Vec::new()))
                    }
                    Type::Named(name, _) if name == "Any" => {
                        Ok(Type::Named("Any".to_string(), Vec::new()))
                    }
                    _ => Err(TypeError {
                        message: "Cannot index a non-array/map/string type".to_string(),
                        expected: None,
                        found: Some(coll_ty),
                        span: collection.span.clone(),
                    }),
                }
            }
            Expr::IndexAssign(collection, index, value) => {
                if let Expr::Identifier(ref name) = collection.node {
                    if let Some((_, is_mut)) = self.env.lookup_full(name) {
                        if !is_mut {
                            return Err(TypeError {
                                message: format!(
                                    "Cannot mutate index of immutable variable '{}'. Use 'mut {}' to allow mutation.",
                                    name, name
                                ),
                                expected: None,
                                found: None,
                                span: collection.span.clone(),
                            });
                        }
                    }
                }
                let coll_ty = self.check_expr(collection)?;
                let index_ty = self.check_expr(index)?;
                let value_ty = self.check_expr(value)?;

                match coll_ty {
                    Type::Array(inner) => {
                        if index_ty != Type::Named("int".to_string(), Vec::new()) {
                            return Err(TypeError {
                                message: "Array index must be an int".to_string(),
                                expected: Some(Type::Named("int".to_string(), Vec::new())),
                                found: Some(index_ty),
                                span: index.span.clone(),
                            });
                        }
                        if value_ty != *inner
                            && value_ty != Type::Named("null".to_string(), Vec::new())
                        {
                            return Err(TypeError {
                                message: "Type mismatch in array assignment".to_string(),
                                expected: Some(*inner),
                                found: Some(value_ty),
                                span: value.span.clone(),
                            });
                        }
                        Ok(value_ty)
                    }
                    Type::Map(key_ty, val_ty) => {
                        if index_ty != *key_ty
                            && index_ty != Type::Named("null".to_string(), Vec::new())
                        {
                            return Err(TypeError {
                                message: "Map key type mismatch".to_string(),
                                expected: Some(*key_ty),
                                found: Some(index_ty),
                                span: index.span.clone(),
                            });
                        }
                        if value_ty != *val_ty
                            && value_ty != Type::Named("null".to_string(), Vec::new())
                        {
                            return Err(TypeError {
                                message: "Map value type mismatch".to_string(),
                                expected: Some(*val_ty),
                                found: Some(value_ty),
                                span: value.span.clone(),
                            });
                        }
                        Ok(value_ty)
                    }
                    Type::Named(name, _) if name == "Any" => Ok(value_ty),
                    _ => Err(TypeError {
                        message: "Cannot assign to index of non-array/map type".to_string(),
                        expected: None,
                        found: Some(coll_ty),
                        span: collection.span.clone(),
                    }),
                }
            }
            Expr::Try(inner) => {
                let inner_ty = self.check_expr(inner)?;
                match inner_ty {
                    Type::Result(t) => Ok(*t),
                    Type::Option(t) => Ok(*t),
                    _ => Err(TypeError {
                        message: "Cannot use '?' on a type that is not a Result or Option"
                            .to_string(),
                        expected: None,
                        found: Some(inner_ty),
                        span: expr.span.clone(),
                    }),
                }
            }
            Expr::UnwrapOrElse(inner, block) => {
                let inner_ty = self.check_expr(inner)?;
                let unwrapped_ty = match inner_ty {
                    Type::Result(t) | Type::Option(t) => *t,
                    _ => {
                        return Err(TypeError {
                            message: "Cannot use 'or' on a type that is not a Result or Option"
                                .to_string(),
                            expected: None,
                            found: Some(inner_ty),
                            span: expr.span.clone(),
                        });
                    }
                };
                self.check_stmt(block)?;
                if !Self::stmt_always_exits(&block.node) {
                    let fallback_expr = match &block.node {
                        Stmt::Block(stmts) => stmts.last().and_then(|s| match &s.node {
                            Stmt::Expr(e) => Some(e),
                            _ => None,
                        }),
                        Stmt::Expr(e) => Some(e),
                        _ => None,
                    };
                    if let Some(fb) = fallback_expr {
                        let fb_ty = self.check_expr(fb)?;
                        if !self.types_match(&unwrapped_ty, &fb_ty) {
                            return Err(TypeError {
                                message: format!(
                                    "'or' fallback expression type '{}' is not compatible with expected '{}'",
                                    fb_ty, unwrapped_ty
                                ),
                                expected: Some(unwrapped_ty),
                                found: Some(fb_ty),
                                span: fb.span.clone(),
                            });
                        }
                    } else {
                        return Err(TypeError {
                            message: "'or' fallback block must return, call error(), or evaluate to a compatible value".to_string(),
                            expected: Some(unwrapped_ty),
                            found: None,
                            span: block.span.clone(),
                        });
                    }
                }
                Ok(unwrapped_ty)
            }
            Expr::This => {
                if let Some(class_name) = &self.current_class_name {
                    Ok(Type::Named(class_name.clone(), Vec::new()))
                } else {
                    Ok(Type::Named("this".to_string(), Vec::new()))
                }
            }
            Expr::Super => Ok(Type::Named("super".to_string(), Vec::new())),
            Expr::Await(inner) => {
                let inner_ty = self.check_expr(inner)?;
                match inner_ty {
                    Type::Named(n, mut args) if n == "Future" && args.len() == 1 => {
                        Ok(args.remove(0))
                    }
                    Type::Named(n, _) if n == "Any" => Ok(Type::Named("Any".to_string(), Vec::new())),
                    other => Err(TypeError {
                        message: "Cannot use 'await' on a non-Future type".to_string(),
                        expected: None,
                        found: Some(other),
                        span: expr.span.clone(),
                    }),
                }
            }
            Expr::Lambda {
                params,
                return_type,
                body,
            } => {
                self.env.enter_scope();
                let prev_return = self.current_return_type.clone();
                self.current_return_type = return_type.clone().or_else(|| {
                    Some(Type::Named("Any".to_string(), Vec::new()))
                });

                let mut param_tys = Vec::new();
                for p in params {
                    let resolved = self.env.resolve_type(&p.param_type);
                    self.env.define(p.name.clone(), resolved.clone(), false);
                    param_tys.push(resolved);
                }

                // Infer return type from single `return <expr>` body when omitted
                let inferred_ret = if let Stmt::Return(Some(ret_expr)) = &body.node {
                    self.check_expr(ret_expr)?
                } else {
                    self.check_stmt(body)?;
                    return_type
                        .clone()
                        .unwrap_or_else(|| Type::Named("Any".to_string(), Vec::new()))
                };

                self.current_return_type = prev_return;
                self.env.exit_scope();
                Ok(Type::Function(param_tys, Box::new(inferred_ret)))
            }
            Expr::Match(target, arms) => {
                let target_ty = self.check_expr(target)?;

                if arms.is_empty() {
                    return Err(TypeError {
                        message: "Match expression must have at least one arm".to_string(),
                        expected: None,
                        found: None,
                        span: expr.span.clone(),
                    });
                }

                let mut has_catch_all = false;
                let mut common_ret_ty: Option<Type> = None;

                for (pat, arm_expr) in arms {
                    self.env.enter_scope();
                    match pat {
                        ast::MatchPattern::CatchAll => {
                            has_catch_all = true;
                        }
                        ast::MatchPattern::Identifier(id) => {
                            has_catch_all = true;
                            self.env.define(id.clone(), target_ty.clone(), false);
                        }
                        ast::MatchPattern::Literal(_) => {}
                    }

                    let arm_ty = self.check_expr(arm_expr)?;
                    self.env.exit_scope();

                    if let Some(ref c_ty) = common_ret_ty {
                        if !self.types_match(c_ty, &arm_ty) {
                            return Err(TypeError {
                                message: format!(
                                    "Match arms have incompatible return types. Expected {:?}, found {:?}",
                                    c_ty, arm_ty
                                ),
                                expected: Some(c_ty.clone()),
                                found: Some(arm_ty),
                                span: arm_expr.span.clone(),
                            });
                        }
                    } else {
                        common_ret_ty = Some(arm_ty);
                    }
                }

                if !has_catch_all {
                    return Err(TypeError {
                        message: "Match expression must have a catch-all `_ => ...` arm to guarantee exhaustiveness".to_string(),
                        expected: None,
                        found: None,
                        span: expr.span.clone(),
                    });
                }

                Ok(common_ret_ty.unwrap())
            }
        }
    }
}
