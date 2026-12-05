//! The optimiser settings handed to sacess.
//!
//! `SacessConfC` mirrors `modules/sacess/include/input/sacess_conf.h` field
//! for field; that header is the source of truth. The pointers borrow from
//! `SacessConfStorage`, which the context keeps alive next to it.

use std::{
    ffi::CString,
    mem::{offset_of, size_of},
    os::raw::{c_char, c_double, c_int, c_long},
    ptr,
};

use crate::config::{CuqdynConfigRs, MethodName, ParallelizationName};

#[repr(C)]
#[derive(Debug)]
pub struct SacessConfC {
    // run
    pub log_scale: c_int,
    pub output: c_int,
    pub verbose: c_int,
    pub local_search: c_int,
    pub maxevaluation: c_double,
    pub maxtime: c_double,
    pub vtr: c_double,

    // method
    pub method: c_int,
    pub prob_bound: c_double,
    pub nstuck_solution: c_int,
    pub dim_ref: c_int,
    pub ndiverse: c_int,
    pub combination: c_int,
    pub n_stuck: c_int,
    pub solver: *const c_char,
    pub finish: *const c_char,
    pub evalmax: c_long,
    pub tol: c_int,
    pub iterprint: c_int,
    pub n1: c_int,
    pub n2: c_int,
    pub balance: c_double,
    pub bestx: c_int,

    // parallelization
    pub has_parallelization: c_int,
    pub par_type: c_int,
    pub reception_threshold: c_int,
    pub evals_threshold: c_int,
    pub mult_num_send_sol: c_int,
    pub minimum_num_send_sol: c_int,
    pub migration_max_time: c_double,

    // problem
    pub dim: c_int,
    pub lb: *const c_double,
    pub ub: *const c_double,
    pub n_init_solutions: c_int,
    pub init_solutions: *const c_double,
}

/// Owns what `SacessConfC` points into. The heap buffers do not move when
/// this struct moves, so the pointers stay valid as long as it lives.
#[derive(Debug)]
pub struct SacessConfStorage {
    solver: CString,
    finish: Option<CString>,
    lb: Vec<f64>,
    ub: Vec<f64>,
    init_solutions: Vec<f64>,
}

/// Builds the C view of the optimiser settings of a validated config.
/// Validation has already rejected NUL bytes and checked every length.
pub fn build(conf: &CuqdynConfigRs) -> (SacessConfC, SacessConfStorage) {
    let os = conf.opt_solver();
    let run = os.run();
    let sc = run.stopping_criteria();
    let m = os.method();
    let uo = m.user_options();
    let go = m.global_options();
    let lo = m.local_options();

    let storage = SacessConfStorage {
        solver: CString::new(lo.solver().as_bytes()).unwrap_or_default(),
        finish: lo
            .finish()
            .as_ref()
            .map(|f| CString::new(f.as_bytes()).unwrap_or_default()),
        lb: conf.bounds().lb().clone(),
        ub: conf.bounds().ub().clone(),
        init_solutions: os.init_solutions().iter().flatten().copied().collect(),
    };

    let par = os.parallelization().as_ref();

    let c = SacessConfC {
        log_scale: *run.log_scale(),
        output: *run.output(),
        verbose: *run.verbose(),
        local_search: *run.local_search(),
        maxevaluation: *sc.maxevaluation(),
        maxtime: *sc.maxtime(),
        vtr: *sc.vtr(),

        method: match m.name() {
            MethodName::EssSeq => 0,
            MethodName::SaCess => 1,
        },
        prob_bound: *uo.prob_bound(),
        nstuck_solution: *uo.nstuck_solution(),
        dim_ref: *go.dim_ref(),
        ndiverse: *go.ndiverse(),
        combination: *go.combination(),
        n_stuck: *go.n_stuck(),
        solver: storage.solver.as_ptr(),
        finish: storage.finish.as_ref().map_or(ptr::null(), |f| f.as_ptr()),
        evalmax: *lo.evalmax(),
        tol: *lo.tol(),
        iterprint: *lo.iterprint(),
        n1: *lo.n1(),
        n2: *lo.n2(),
        balance: *lo.balance(),
        bestx: *lo.bestx(),

        has_parallelization: c_int::from(par.is_some()),
        par_type: par.map_or(0, |p| match p.name() {
            ParallelizationName::Cooperative => 0,
            ParallelizationName::Island => 1,
        }),
        reception_threshold: par.map_or(0, |p| *p.reception_threshold()),
        evals_threshold: par.map_or(0, |p| *p.evals_threshold()),
        mult_num_send_sol: par.map_or(0, |p| *p.mult_num_send_sol()),
        minimum_num_send_sol: par.map_or(0, |p| *p.minimum_num_send_sol()),
        migration_max_time: par.map_or(0.0, |p| *p.migration_max_time()),

        dim: *conf.ode_expr().p_count(),
        lb: storage.lb.as_ptr(),
        ub: storage.ub.as_ptr(),
        n_init_solutions: os.init_solutions().len() as c_int,
        init_solutions: storage.init_solutions.as_ptr(),
    };

    (c, storage)
}

/// Offsets of every field of `SacessConfC`, in declaration order, so a C
/// test can compare them with `offsetof` on `SacessConf`.
pub fn layout() -> (usize, Vec<usize>) {
    let offsets = vec![
        offset_of!(SacessConfC, log_scale),
        offset_of!(SacessConfC, output),
        offset_of!(SacessConfC, verbose),
        offset_of!(SacessConfC, local_search),
        offset_of!(SacessConfC, maxevaluation),
        offset_of!(SacessConfC, maxtime),
        offset_of!(SacessConfC, vtr),
        offset_of!(SacessConfC, method),
        offset_of!(SacessConfC, prob_bound),
        offset_of!(SacessConfC, nstuck_solution),
        offset_of!(SacessConfC, dim_ref),
        offset_of!(SacessConfC, ndiverse),
        offset_of!(SacessConfC, combination),
        offset_of!(SacessConfC, n_stuck),
        offset_of!(SacessConfC, solver),
        offset_of!(SacessConfC, finish),
        offset_of!(SacessConfC, evalmax),
        offset_of!(SacessConfC, tol),
        offset_of!(SacessConfC, iterprint),
        offset_of!(SacessConfC, n1),
        offset_of!(SacessConfC, n2),
        offset_of!(SacessConfC, balance),
        offset_of!(SacessConfC, bestx),
        offset_of!(SacessConfC, has_parallelization),
        offset_of!(SacessConfC, par_type),
        offset_of!(SacessConfC, reception_threshold),
        offset_of!(SacessConfC, evals_threshold),
        offset_of!(SacessConfC, mult_num_send_sol),
        offset_of!(SacessConfC, minimum_num_send_sol),
        offset_of!(SacessConfC, migration_max_time),
        offset_of!(SacessConfC, dim),
        offset_of!(SacessConfC, lb),
        offset_of!(SacessConfC, ub),
        offset_of!(SacessConfC, n_init_solutions),
        offset_of!(SacessConfC, init_solutions),
    ];
    (size_of::<SacessConfC>(), offsets)
}
