use ast::Type;
use std::collections::{HashMap, HashSet};

#[derive(Clone)]
pub struct MethodSignature {
    pub type_params: Vec<String>,
    pub params: Vec<Type>,
    pub return_type: Option<Type>,
}

#[derive(Clone)]
pub struct ClassSignature {
    pub type_params: Vec<String>,
    pub extends: Option<String>,
    pub implements: Vec<String>,
    pub fields: HashMap<String, Type>,
    pub primary_constructor: Vec<Type>,
    pub methods: HashMap<String, MethodSignature>,
}

pub struct TypeEnv {
    scopes: Vec<HashMap<String, (Type, bool)>>, // bool is `is_mut`
    pub classes: HashMap<String, ClassSignature>,
    pub type_aliases: HashMap<String, Type>,
    pub functions: HashMap<String, MethodSignature>,
}

impl TypeEnv {
    pub fn new() -> Self {
        Self {
            scopes: vec![HashMap::new()],
            classes: HashMap::new(),
            type_aliases: HashMap::new(),
            functions: HashMap::new(),
        }
    }

    pub fn enter_scope(&mut self) {
        self.scopes.push(HashMap::new());
    }

    pub fn exit_scope(&mut self) {
        self.scopes.pop();
    }

    pub fn define(&mut self, name: String, ty: Type, is_mut: bool) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name, (ty, is_mut));
        }
    }

    pub fn lookup(&self, name: &str) -> Option<Type> {
        self.lookup_full(name).map(|(ty, _)| ty)
    }

    pub fn lookup_full(&self, name: &str) -> Option<(Type, bool)> {
        for scope in self.scopes.iter().rev() {
            if let Some((ty, is_mut)) = scope.get(name) {
                return Some((ty.clone(), *is_mut));
            }
        }
        None
    }

    pub fn resolve_type(&self, ty: &Type) -> Type {
        match ty {
            Type::Named(name, args) => {
                if args.is_empty() {
                    if let Some(resolved) = self.type_aliases.get(name) {
                        return self.resolve_type(resolved);
                    }
                }
                Type::Named(
                    name.clone(),
                    args.iter().map(|a| self.resolve_type(a)).collect(),
                )
            }
            Type::Array(inner) => Type::Array(Box::new(self.resolve_type(inner))),
            Type::Map(k, v) => Type::Map(
                Box::new(self.resolve_type(k)),
                Box::new(self.resolve_type(v)),
            ),
            Type::Nullable(inner) => Type::Nullable(Box::new(self.resolve_type(inner))),
            Type::Result(inner) => Type::Result(Box::new(self.resolve_type(inner))),
            Type::Option(inner) => Type::Option(Box::new(self.resolve_type(inner))),
            Type::Function(params, ret) => Type::Function(
                params.iter().map(|p| self.resolve_type(p)).collect(),
                Box::new(self.resolve_type(ret)),
            ),
        }
    }

    pub fn substitute_type(&self, ty: &Type, subst: &HashMap<String, Type>) -> Type {
        match ty {
            Type::Named(name, args) => {
                if args.is_empty() {
                    if let Some(rep) = subst.get(name) {
                        return rep.clone();
                    }
                }
                Type::Named(
                    name.clone(),
                    args.iter().map(|a| self.substitute_type(a, subst)).collect(),
                )
            }
            Type::Array(inner) => Type::Array(Box::new(self.substitute_type(inner, subst))),
            Type::Map(k, v) => Type::Map(
                Box::new(self.substitute_type(k, subst)),
                Box::new(self.substitute_type(v, subst)),
            ),
            Type::Nullable(inner) => Type::Nullable(Box::new(self.substitute_type(inner, subst))),
            Type::Result(inner) => Type::Result(Box::new(self.substitute_type(inner, subst))),
            Type::Option(inner) => Type::Option(Box::new(self.substitute_type(inner, subst))),
            Type::Function(params, ret) => Type::Function(
                params
                    .iter()
                    .map(|p| self.substitute_type(p, subst))
                    .collect(),
                Box::new(self.substitute_type(ret, subst)),
            ),
        }
    }

    pub fn lookup_class_method(
        &self,
        class_name: &str,
        method_name: &str,
    ) -> Option<MethodSignature> {
        let mut current = Some(class_name.to_string());
        let mut visited = HashSet::new();
        while let Some(name) = current {
            if !visited.insert(name.clone()) {
                break;
            }
            if let Some(sig) = self.classes.get(&name) {
                if let Some(method) = sig.methods.get(method_name) {
                    return Some(method.clone());
                }
                current = sig.extends.clone();
            } else {
                break;
            }
        }
        None
    }

    pub fn lookup_class_field(&self, class_name: &str, field_name: &str) -> Option<Type> {
        let mut current = Some(class_name.to_string());
        let mut visited = HashSet::new();
        while let Some(name) = current {
            if !visited.insert(name.clone()) {
                break;
            }
            if let Some(sig) = self.classes.get(&name) {
                if let Some(field_ty) = sig.fields.get(field_name) {
                    return Some(field_ty.clone());
                }
                current = sig.extends.clone();
            } else {
                break;
            }
        }
        None
    }

    pub fn is_subclass_of(&self, sub: &str, parent: &str) -> bool {
        if sub == parent {
            return true;
        }
        let mut current = self.classes.get(sub).and_then(|c| c.extends.clone());
        let mut visited = HashSet::new();
        while let Some(name) = current {
            if name == parent {
                return true;
            }
            if !visited.insert(name.clone()) {
                break;
            }
            current = self.classes.get(&name).and_then(|c| c.extends.clone());
        }
        false
    }
}
