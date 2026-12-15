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

use crate::config::{
    CuqdynConfigRs, AUTO_EVALS_THRESHOLD, AUTO_MIGRATION_MAX_TIME, AUTO_MINIMUM_NUM_SEND_SOL,
    AUTO_MULT_NUM_SEND_SOL, AUTO_RECEPTION_THRESHOLD,
};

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
    solver: Option<CString>,
    finish: Option<CString>,
    lb: Vec<f64>,
    ub: Vec<f64>,
    init_solutions: Vec<f64>,
}

/// What sacess reads as "use the default".
const SACESS_DEFAULT: c_int = -1;

/// Builds the C view of the optimiser settings of a validated config.
/// Validation has already rejected NUL bytes and checked every length.
pub fn build(conf: &CuqdynConfigRs) -> (SacessConfC, SacessConfStorage) {
    let problem = conf.problem();
    let os = conf.opt_solver();
    let run = os.run();
    let sc = run.stopping_criteria();
    let gs = os.method().global_search();
    let lo = os.method().local_options().as_ref();
    let c_string = |s: &String| CString::new(s.as_bytes()).unwrap_or_default();

    let storage = SacessConfStorage {
        solver: lo.map(|lo| c_string(lo.solver())),
        finish: lo.and_then(|lo| lo.finish().as_ref()).map(c_string),
        lb: problem.bounds().lb().clone(),
        ub: problem.bounds().ub().clone(),
        init_solutions: problem.init_solutions().iter().flatten().copied().collect(),
    };

    let par = os.parallelization().as_ref();

    let c = SacessConfC {
        log_scale: *run.log_scale(),
        output: *run.output(),
        verbose: *run.verbose(),
        local_search: c_int::from(lo.is_some()),
        maxevaluation: *sc.maxevaluation(),
        maxtime: *sc.maxtime(),
        vtr: *sc.vtr(),

        method: *gs.solver() as c_int,
        prob_bound: gs.prob_bound().unwrap_or(f64::from(SACESS_DEFAULT)),
        nstuck_solution: gs.nstuck_solution().unwrap_or(SACESS_DEFAULT),
        dim_ref: gs.dim_pop().unwrap_or(SACESS_DEFAULT),
        ndiverse: gs.ndiverse().unwrap_or(SACESS_DEFAULT),
        combination: gs.combination().unwrap_or(SACESS_DEFAULT),
        n_stuck: gs.n_stuck().unwrap_or(SACESS_DEFAULT),
        solver: storage.solver.as_ref().map_or(ptr::null(), |s| s.as_ptr()),
        finish: storage.finish.as_ref().map_or(ptr::null(), |f| f.as_ptr()),
        evalmax: lo.map_or(c_long::from(SACESS_DEFAULT), |lo| *lo.evalmax()),
        tol: lo.map_or(SACESS_DEFAULT, |lo| *lo.tol()),
        iterprint: lo.map_or(SACESS_DEFAULT, |lo| *lo.iterprint()),
        n1: lo.map_or(SACESS_DEFAULT, |lo| *lo.n1()),
        n2: lo.map_or(SACESS_DEFAULT, |lo| *lo.n2()),
        balance: lo.map_or(f64::from(SACESS_DEFAULT), |lo| *lo.balance()),
        bestx: lo.map_or(SACESS_DEFAULT, |lo| *lo.bestx()),

        has_parallelization: c_int::from(par.is_some()),
        par_type: par.map_or(0, |p| *p.name() as c_int),
        reception_threshold: par.map_or(0, |p| {
            p.reception_threshold().unwrap_or(AUTO_RECEPTION_THRESHOLD)
        }),
        evals_threshold: par.map_or(0, |p| p.evals_threshold().unwrap_or(AUTO_EVALS_THRESHOLD)),
        mult_num_send_sol: par.map_or(0, |p| {
            p.mult_num_send_sol().unwrap_or(AUTO_MULT_NUM_SEND_SOL)
        }),
        minimum_num_send_sol: par.map_or(0, |p| {
            p.minimum_num_send_sol()
                .unwrap_or(AUTO_MINIMUM_NUM_SEND_SOL)
        }),
        migration_max_time: par.map_or(0.0, |p| {
            p.migration_max_time().unwrap_or(AUTO_MIGRATION_MAX_TIME)
        }),

        dim: conf.p_count(),
        lb: storage.lb.as_ptr(),
        ub: storage.ub.as_ptr(),
        n_init_solutions: problem.init_solutions().len() as c_int,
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
