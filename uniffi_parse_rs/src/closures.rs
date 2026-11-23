/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at http://mozilla.org/MPL/2.0/. */

use std::hash::{DefaultHasher, Hash, Hasher};

use syn::{
    spanned::Spanned, ParenthesizedGenericArguments, PathArguments, TypeParamBound, TypeTraitObject,
};
use uniffi_meta::ClosureMetadata;

use crate::{
    paths::LookupCache, BuiltinItem, Error, ErrorKind::*, Ir, Item, Namespace, RPath, Result,
    ReturnType,
};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Closure {
    pub argument_types: Vec<syn::Type>,
    pub return_type: ReturnType,
}

impl Closure {
    pub fn hash_value(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        self.hash(&mut hasher);
        hasher.finish()
    }
}

impl Closure {
    pub fn closure_metadata<'ir>(
        &self,
        ir: &'ir Ir,
        cache: &mut LookupCache<'ir>,
        item_path: &RPath<'ir>,
    ) -> Result<ClosureMetadata> {
        let hash = self.hash_value();
        let module_path = item_path.parent()?;
        let (is_async, return_type, throws_type) =
            self.return_type
                .return_type_and_throws(ir, cache, &module_path)?;
        if is_async {
            return Err(Error::new(
                module_path.file_id(),
                self.return_type.span(),
                AsyncClosureInvalid,
            ));
        }

        let argument_types = self
            .argument_types
            .iter()
            .map(|ty| module_path.resolve_uniffi_meta_type(ir, cache, ty, None))
            .collect::<Result<Vec<_>>>()?;

        Ok(ClosureMetadata {
            module_path: module_path.path_string(),
            hash,
            argument_types,
            return_type,
            throws_type,
        })
    }
}

/// Try to resolve an `Arc<dyn Trait>` type into a closure.
///
/// Returns `Ok(None)` for types that aren't closures.
/// Returns `Err(e)` for invalid clousures, e.g. ones without `Send + Sync`
pub fn maybe_resolve_closure_type<'ir>(
    item_path: &RPath<'ir>,
    ir: &'ir Ir,
    cache: &mut LookupCache<'ir>,
    tr: &TypeTraitObject,
) -> Result<Option<Closure>> {
    _maybe_resolve_closure(item_path, ir, cache, tr, true)
}

/// Resolve the content of a `uniffi::closure!` macro.
pub fn resolve_closure_macro<'ir>(
    item_path: &RPath<'ir>,
    ir: &'ir Ir,
    cache: &mut LookupCache<'ir>,
    tr: &TypeTraitObject,
) -> Result<Closure> {
    match _maybe_resolve_closure(item_path, ir, cache, tr, false)? {
        Some(c) => Ok(c),
        None => Err(Error::new(
            item_path.file_id(),
            tr.span(),
            InvalidClosureDef,
        )),
    }
}

fn _maybe_resolve_closure<'ir>(
    item_path: &RPath<'ir>,
    ir: &'ir Ir,
    cache: &mut LookupCache<'ir>,
    tr: &TypeTraitObject,
    require_send_sync: bool,
) -> Result<Option<Closure>> {
    if !tr.bounds.iter().any(|b| match b {
        TypeParamBound::Trait(tb) => {
            item_path.is_builtin(ir, cache, &tb.path, Namespace::Type, BuiltinItem::Fn)
        }
        _ => false,
    }) {
        return Ok(None);
    }

    let mut saw_send = false;
    let mut saw_sync = false;
    let mut closure_args: Option<ParenthesizedGenericArguments> = None;

    for bound in tr.bounds.iter() {
        match bound {
            TypeParamBound::Trait(tb) => {
                if item_path.is_builtin(ir, cache, &tb.path, Namespace::Type, BuiltinItem::Fn) {
                    let last = tb.path.segments.last()
                        .ok_or_else(|| Error::internal("maybe_resolve_closure: tb.path.segments empty after `is_builtin()` matched"))?;
                    let PathArguments::Parenthesized(args) = &last.arguments else {
                        return Err(Error::new_syn(
                            item_path.file_id(),
                            syn::Error::new(tb.span(), "Expected parentheses"),
                        ));
                    };
                    closure_args = Some(args.clone());
                    continue;
                }
                match item_path
                    .resolve(ir, cache, &tb.path, Namespace::Type)?
                    .item()?
                {
                    Item::Builtin(BuiltinItem::Send) => {
                        saw_send = true;
                    }
                    Item::Builtin(BuiltinItem::Sync) => {
                        saw_sync = true;
                    }
                    _ => {
                        return Err(Error::new_syn(
                            item_path.file_id(),
                            syn::Error::new(tb.span(), "Invalid closure trait bound"),
                        ));
                    }
                }
            }
            TypeParamBound::Lifetime(i) => {
                if i.ident != "static" {
                    return Err(Error::new_syn(
                        item_path.file_id(),
                        syn::Error::new(i.span(), "Closures must be 'static"),
                    ));
                }
            }
            b => {
                return Err(Error::new_syn(
                    item_path.file_id(),
                    syn::Error::new(b.span(), "Invalid closure trait bound"),
                ))
            }
        }
    }
    if require_send_sync && !(saw_send && saw_sync) {
        return Err(Error::new_syn(
            item_path.file_id(),
            syn::Error::new(tr.bounds.span(), "Closures must be Send + Sync"),
        ));
    }

    match closure_args {
        None => Ok(None),
        Some(args) => Ok(Some(Closure {
            argument_types: args.inputs.into_iter().collect(),
            return_type: ReturnType {
                return_ty: args.output,
            },
        })),
    }
}
