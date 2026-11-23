/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at http://mozilla.org/MPL/2.0/. */

use crate::{ffiops, util::create_metadata_items};
use proc_macro2::TokenStream;
use quote::quote;
use syn::{
    parse::{Parse, ParseStream},
    spanned::Spanned,
    PathArguments, TraitBound,
};

pub struct Closure {
    argument_types: Vec<syn::Type>,
    return_type: syn::ReturnType,
}

impl Parse for Closure {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let tb: TraitBound = input.parse()?;
        let span = tb.span();
        let expected_msg = "Expected Fn([arg_types]) -> [return_type]";
        let Some(seg) = tb.path.segments.into_iter().next_back() else {
            return Err(syn::Error::new(span, expected_msg));
        };
        if seg.ident != "Fn" {
            return Err(syn::Error::new(span, expected_msg));
        }
        let PathArguments::Parenthesized(args) = seg.arguments else {
            return Err(syn::Error::new(
                span,
                "Expected Fn([arg_types]) -> [return_type]",
            ));
        };
        Ok(Self {
            argument_types: args.inputs.into_iter().collect(),
            return_type: args.output,
        })
    }
}

pub fn expand_closure(closure: Closure, hash: u64) -> syn::Result<TokenStream> {
    let meta_static_var = meta_static_var(&closure, hash)?;

    let Closure {
        argument_types,
        return_type,
    } = closure;

    Ok(quote! {
        #[doc(hidden)]
        #[automatically_derived]
        unsafe impl ::uniffi::FfiConverterArc<crate::UniFfiTag>
            for dyn ::std::ops::Fn(#(#argument_types),*) #return_type + 'static + ::std::marker::Send + ::std::marker::Sync
        {
            type FfiType = ::uniffi::ffi::Handle;

            fn lower(obj: ::std::sync::Arc<Self>) -> Self::FfiType {
                ::uniffi::deps::trace!("lower: closure {:?}", ::std::sync::Arc::as_ptr(&obj));
                // Wrap `obj` in a second arc and create the handle from that.
                // https://mozilla.github.io/uniffi-rs/latest/internals/object_references.html
                ::uniffi::ffi::Handle::from_arc(::std::sync::Arc::new(obj))
            }

            fn try_lift(handle: Self::FfiType) -> ::uniffi::Result<::std::sync::Arc<Self>> {
                use ::std::clone::Clone;
                let obj: ::std::sync::Arc<::std::sync::Arc<Self>> = unsafe { handle.into_arc() };
                ::std::result::Result::Ok((*obj).clone())
            }

            fn write(obj: ::std::sync::Arc<Self>, buf: &mut ::std::vec::Vec<u8>) {
                ::uniffi::deps::bytes::BufMut::put_u64(buf, Self::lower(obj).as_raw());
            }

            fn try_read(buf: &mut &[u8]) -> ::uniffi::Result<::std::sync::Arc<Self>> {
                ::uniffi::check_remaining(buf, 8)?;
                Self::try_lift(::uniffi::ffi::Handle::from_raw_unchecked(
                    ::uniffi::deps::bytes::Buf::get_u64(buf),
                ))
            }

            #[allow(clippy::large_const_arrays)]
            const TYPE_ID_META: ::uniffi::MetadataBuffer =
                ::uniffi::MetadataBuffer::from_code(::uniffi::metadata::codes::TYPE_CLOSURE)
                    .concat_u64(#hash);
        }

        #meta_static_var
    })
}

pub fn meta_static_var(closure: &Closure, hash: u64) -> syn::Result<TokenStream> {
    let arg_count = closure.argument_types.len() as u32;
    let return_type = match &closure.return_type {
        syn::ReturnType::Default => quote! { () },
        syn::ReturnType::Type(_, ty) => quote! { #ty },
    };
    let arg_type_ids = closure.argument_types.iter().map(ffiops::type_id_meta);
    let return_type_id = ffiops::type_id_meta(&return_type);

    let metadata_expr = quote! {
        ::uniffi::MetadataBuffer::from_code(::uniffi::metadata::codes::CLOSURE)
            .concat_str(module_path!())
            .concat_u64(#hash)
            .concat_u32(#arg_count)
            #(.concat(#arg_type_ids))*
            .concat(#return_type_id)
    };
    Ok(create_metadata_items(
        "closure",
        // Closures don't have a natural name, just use the hash as the name
        &hash.to_string(),
        metadata_expr,
        None,
    ))
}
