/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at http://mozilla.org/MPL/2.0/. */

use anyhow::Result;
use askama::Template;
use std::borrow::Borrow;

use crate::{interface::*, to_askama_error};
use heck::ToShoutySnakeCase;

#[derive(Template)]
#[template(syntax = "rs", escape = "none", path = "scaffolding_template.rs")]
pub struct RustScaffolding<'a> {
    ci: &'a ComponentInterface,
    udl_base_name: &'a str,
}
impl<'a> RustScaffolding<'a> {
    pub fn new(ci: &'a ComponentInterface, udl_base_name: &'a str) -> Self {
        Self { ci, udl_base_name }
    }
}
mod filters {
    use super::*;

    #[askama::filter_fn]
    pub fn type_rs(
        type_: &Type,
        _values: &dyn askama::Values,
        ci: &ComponentInterface,
    ) -> Result<String, askama::Error> {
        type_rs_inner(type_, ci)
    }

    /// Render the Rust type of a function/method/constructor argument.
    /// `[ByMutRef] bytes` lowers to `&mut [u8]` (checked first) and
    /// `[ByRef] bytes` to `&[u8]`, so scaffolding matches the zero-copy FFI
    /// path; other by-ref args get a plain `&` prefix.
    #[askama::filter_fn]
    pub fn arg_rs(
        arg: &Argument,
        _values: &dyn askama::Values,
        ci: &ComponentInterface,
    ) -> Result<String, askama::Error> {
        if arg.is_borrowed_bytes_mut() {
            return Ok("&mut [u8]".to_string());
        }
        if arg.is_borrowed_bytes() {
            return Ok("&[u8]".to_string());
        }
        let rendered = type_rs_inner(&arg.as_type(), ci)?;
        Ok(if arg.is_borrowed() {
            format!("&{rendered}")
        } else {
            rendered
        })
    }

    fn type_rs_inner(type_: &Type, ci: &ComponentInterface) -> Result<String, askama::Error> {
        Ok(match type_ {
            Type::Int8 => "i8".into(),
            Type::UInt8 => "u8".into(),
            Type::Int16 => "i16".into(),
            Type::UInt16 => "u16".into(),
            Type::Int32 => "i32".into(),
            Type::UInt32 => "u32".into(),
            Type::Int64 => "i64".into(),
            Type::UInt64 => "u64".into(),
            Type::Float32 => "f32".into(),
            Type::Float64 => "f64".into(),
            Type::Boolean => "bool".into(),
            Type::String => "::std::string::String".into(),
            Type::Bytes => "::std::vec::Vec<u8>".into(),
            Type::Timestamp => "::std::time::SystemTime".into(),
            Type::Duration => "::std::time::Duration".into(),
            Type::Enum { name, .. } | Type::Record { name, .. } => format!("r#{name}"),
            Type::Object { name, imp, .. } => {
                format!("::std::sync::Arc<{}>", imp.rust_name_for(name))
            }
            Type::CallbackInterface { name, .. } => format!("Box<dyn r#{name}>"),
            Type::Box { inner_type } => {
                format!("::std::boxed::Box<{}>", type_rs_inner(inner_type, ci)?)
            }
            Type::Optional { inner_type } => {
                format!("::std::option::Option<{}>", type_rs_inner(inner_type, ci)?)
            }
            Type::Sequence { inner_type } => {
                format!("std::vec::Vec<{}>", type_rs_inner(inner_type, ci)?)
            }
            Type::Map {
                key_type,
                value_type,
            } => format!(
                "::std::collections::HashMap<{}, {}>",
                type_rs_inner(key_type, ci)?,
                type_rs_inner(value_type, ci)?
            ),
            Type::Set { inner_type } => {
                format!(
                    "::std::collections::HashSet<{}>",
                    type_rs_inner(inner_type, ci)?
                )
            }
            Type::Custom { name, .. } => format!("r#{name}"),
            Type::Closure { hash } => {
                let closure = ci
                    .get_closure_definition(*hash)
                    .ok_or_else(|| to_askama_error(&format!(
                        "Closure definition not found (namespace: {}, hash: {hash})",
                        ci.namespace(),
                    )))?;
                let mut arguments = String::new();
                for (i, a) in closure.argument_types.iter().enumerate() {
                    if i > 0 {
                        arguments.push_str(", ");
                    }
                    arguments.push_str(&type_rs_inner(a, ci)?);
                }
                let return_type = match (&closure.return_type, &closure.throws_type) {
                    (Some(r), Some(e)) => format!(
                        "::std::result::Result<{}, {}>",
                        type_rs_inner(r, ci)?,
                        type_rs_inner(e, ci)?,
                    ),
                    (Some(r), None) => type_rs_inner(r, ci)?,
                    (None, Some(r)) => {
                        format!("::std::result::Result<(), {}>", type_rs_inner(r, ci)?,)
                    }
                    (None, None) => "()".to_string(),
                };
                format!(
                    "::std::sync::Arc<dyn ::std::ops::Fn({}) -> {} + ::std::marker::Send + ::std::marker::Sync>",
                    arguments, return_type
                )
            }
        })
    }
}
