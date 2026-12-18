#![allow(static_mut_refs)]
#![deny(clippy::unwrap_used, clippy::expect_used)]
pub mod config;
pub mod context;
mod models;
pub mod sacess_conf;

use std::ffi::{c_char, c_int, c_void, CStr};
use std::slice;

use crate::context::{CuqdynConfigC, CuqdynContext};
use crate::sacess_conf::SacessConfC;

/// A C string argument as UTF-8, or the error to print.
unsafe fn arg_str<'a>(p: *const c_char, what: &str) -> Result<&'a str, String> {
    if p.is_null() {
        return Err(format!("no {} file given", what));
    }
    CStr::from_ptr(p)
        .to_str()
        .map_err(|_| format!("the {} file name is not valid UTF-8", what))
}

/// Reads and checks the configuration. On error it prints it and returns NULL.
#[allow(clippy::missing_safety_doc)]
#[no_mangle]
pub unsafe extern "C" fn build_cuqdyn_context_from_file(
    config: *const c_char,
    solver_override: *const c_char,
) -> *const c_void {
    let config = match arg_str(config, "configuration") {
        Ok(c) => c,
        Err(e) => {
            eprintln!("ERROR: {}", e);
            return std::ptr::null();
        }
    };
    let solver = if solver_override.is_null() {
        None
    } else {
        match arg_str(solver_override, "solver") {
            Ok(s) => Some(s),
            Err(e) => {
                eprintln!("ERROR: {}", e);
                return std::ptr::null();
            }
        }
    };

    match CuqdynContext::new_from_files(config, solver) {
        Ok(context) => Box::into_raw(Box::new(context)) as *mut c_void,
        Err(e) => {
            eprintln!("ERROR: {}", e);
            std::ptr::null()
        }
    }
}

#[allow(clippy::missing_safety_doc)]
#[no_mangle]
pub unsafe extern "C" fn destroy_cuqdyn_context(context: *mut c_void) {
    if !context.is_null() {
        drop(Box::from_raw(context as *mut CuqdynContext));
    }
}

#[allow(clippy::missing_safety_doc)]
#[no_mangle]
pub unsafe extern "C" fn get_cuqdyn_conf(context: *const c_void) -> *const CuqdynConfigC {
    if context.is_null() {
        panic!("Tried to get config with a null context")
    }

    let context = &mut *(context as *mut CuqdynContext);

    context.c_config()
}

/// Settings of the optimiser, valid until `destroy_cuqdyn_context`.
#[allow(clippy::missing_safety_doc)]
#[no_mangle]
pub unsafe extern "C" fn get_sacess_conf(context: *const c_void) -> *const SacessConfC {
    if context.is_null() {
        return std::ptr::null();
    }

    let context = &*(context as *const CuqdynContext);

    context.sacess_conf()
}

/// Copies at most `n` field offsets of `SacessConfC` and returns its size.
#[allow(clippy::missing_safety_doc)]
#[no_mangle]
pub unsafe extern "C" fn sacess_conf_layout(offsets: *mut usize, n: usize) -> usize {
    copy_layout(sacess_conf::layout(), offsets, n)
}

/// As `sacess_conf_layout`, for `CuqdynConfigC`.
#[allow(clippy::missing_safety_doc)]
#[no_mangle]
pub unsafe extern "C" fn cuqdyn_conf_layout(offsets: *mut usize, n: usize) -> usize {
    copy_layout(context::cuqdyn_conf_layout(), offsets, n)
}

unsafe fn copy_layout(layout: (usize, Vec<usize>), offsets: *mut usize, n: usize) -> usize {
    let (size, fields) = layout;
    if !offsets.is_null() {
        let out = slice::from_raw_parts_mut(offsets, n);
        for (o, f) in out.iter_mut().zip(fields.iter()) {
            *o = *f;
        }
    }
    size
}

/// Turns the debug messages of cuqdyn-rs on (non-zero) or off, the default.
#[no_mangle]
pub extern "C" fn cuqdyn_rs_set_debug_log(on: c_int) {
    models::DEBUG_LOG.store(on != 0, std::sync::atomic::Ordering::Relaxed);
}

#[allow(clippy::missing_safety_doc)]
#[no_mangle]
pub unsafe extern "C" fn eval_f_exprs(
    t: f64,
    y: *mut f64,
    ydot: *mut f64,
    params: *mut f64,
    context: *mut c_void,
) {
    if context.is_null() {
        panic!("Tried to eval states f expr with a null context")
    }

    let context = &mut *(context as *mut CuqdynContext);

    let cuqdyn_conf = context.rs_config();

    let y: &[f64] = slice::from_raw_parts(y, cuqdyn_conf.y_count() as usize);
    let ydot: &mut [f64] = slice::from_raw_parts_mut(ydot, cuqdyn_conf.y_count() as usize);
    let p: &[f64] = slice::from_raw_parts_mut(params, cuqdyn_conf.p_count() as usize);

    context.eval_f_exprs(t, y, ydot, p)
}
