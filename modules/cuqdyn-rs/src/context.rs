use getset::Getters;
use std::{
    convert::TryFrom,
    ffi::{c_void, CString},
    mem::{offset_of, size_of},
    os::raw::c_char,
};

pub use crate::config::{
    ConfigError, CostOptions, CuqdynConfigRs, EstimationInitialCondition, FimOptions,
    FimParameterization, ResidualModel,
};
use crate::{
    models::{self, Model},
    sacess_conf::{self, SacessConfC, SacessConfStorage},
};

#[repr(C)]
#[derive(Debug)]
pub struct OdeExprC {
    y_count: i32,
    p_count: i32,
    exprs: *const *const c_char,
}

#[repr(C)]
#[derive(Debug)]
pub struct TolerancesC {
    rtol: f64,
    atol_len: i32,
    atol: *const f64,
}

#[repr(C)]
#[derive(Debug)]
pub struct Y0C {
    len: i32,
    array: *const f64,
}

#[repr(C)]
#[derive(Debug)]
pub struct CostOptionsC {
    residual_model: ResidualModel,
    sigma_len: i32,
    sigma: *const f64,
    sigma_is_known: i32,
    sigma_floor: f64,
    weights_len: i32,
    weights: *const f64,
}

#[repr(C)]
#[derive(Debug)]
pub struct FimOptionsC {
    parameterization: FimParameterization,
    relative_ridge: f64,
    rank_tol_factor: f64,
    weak_fraction_threshold: f64,
}

/// How the processes of an MPI run are split; 0 is "auto".
#[repr(C)]
#[derive(Debug)]
pub struct ParallelOptionsC {
    parallel_fits: i32,
    sacess_workers: i32,
}

#[repr(C)]
#[derive(Debug)]
pub struct CuqdynConfigC {
    tolerances: TolerancesC,
    ode_expr: OdeExprC,
    time_scaling: f64,
    y0: Y0C,
    estimation_initial_condition: EstimationInitialCondition,
    /// Predictive region level; bands are nominally 1 - 2*alp.
    alp: f64,
    cost: CostOptionsC,
    fim: FimOptionsC,
    parallel: ParallelOptionsC,
}

/// Size and field offsets of `CuqdynConfigC`. A C test compares them with `CuqdynConf`.
pub fn cuqdyn_conf_layout() -> (usize, Vec<usize>) {
    let t = offset_of!(CuqdynConfigC, tolerances);
    let o = offset_of!(CuqdynConfigC, ode_expr);
    let y = offset_of!(CuqdynConfigC, y0);
    let c = offset_of!(CuqdynConfigC, cost);
    let f = offset_of!(CuqdynConfigC, fim);
    let p = offset_of!(CuqdynConfigC, parallel);
    let offsets = vec![
        t + offset_of!(TolerancesC, rtol),
        t + offset_of!(TolerancesC, atol_len),
        t + offset_of!(TolerancesC, atol),
        o + offset_of!(OdeExprC, y_count),
        o + offset_of!(OdeExprC, p_count),
        o + offset_of!(OdeExprC, exprs),
        offset_of!(CuqdynConfigC, time_scaling),
        y + offset_of!(Y0C, len),
        y + offset_of!(Y0C, array),
        offset_of!(CuqdynConfigC, estimation_initial_condition),
        offset_of!(CuqdynConfigC, alp),
        c + offset_of!(CostOptionsC, residual_model),
        c + offset_of!(CostOptionsC, sigma_len),
        c + offset_of!(CostOptionsC, sigma),
        c + offset_of!(CostOptionsC, sigma_is_known),
        c + offset_of!(CostOptionsC, sigma_floor),
        c + offset_of!(CostOptionsC, weights_len),
        c + offset_of!(CostOptionsC, weights),
        f + offset_of!(FimOptionsC, parameterization),
        f + offset_of!(FimOptionsC, relative_ridge),
        f + offset_of!(FimOptionsC, rank_tol_factor),
        f + offset_of!(FimOptionsC, weak_fraction_threshold),
        p + offset_of!(ParallelOptionsC, parallel_fits),
        p + offset_of!(ParallelOptionsC, sacess_workers),
    ];
    (size_of::<CuqdynConfigC>(), offsets)
}

#[derive(Getters)]
pub struct CuqdynContext {
    /// Borrows the equations from the config, so Drop frees it first.
    model: Option<Box<dyn Model>>,
    rs_config: *const c_void,
    #[get = "pub"]
    c_config: CuqdynConfigC,
    #[get = "pub"]
    sacess_conf: SacessConfC,

    _sacess_storage: SacessConfStorage,
    _ode_exprs_vec: Vec<CString>,
    _ode_exprs_pointers: Vec<*const c_char>,
}

impl CuqdynContext {
    /// Reads, merges and validates the configuration files.
    pub fn new_from_files(
        config: &str,
        solver_override: Option<&str>,
    ) -> Result<Self, ConfigError> {
        let conf = CuqdynConfigRs::from_files(config, solver_override)?;
        Self::build(conf).map_err(|e| ConfigError {
            file: config.to_string(),
            ..e
        })
    }

    /// Validates a config built in code (the presets) and wraps it.
    pub fn new_from_config(rs_config: CuqdynConfigRs) -> Result<Self, ConfigError> {
        rs_config.validate().map_err(|e| ConfigError {
            file: String::new(),
            path: e.path,
            message: e.message,
        })?;
        Self::build(rs_config)
    }

    pub fn eval_f_exprs(&mut self, t: f64, y: &[f64], ydot: &mut [f64], p: &[f64]) {
        if let Some(model) = self.model.as_mut() {
            model.eval(t, y, ydot, p)
        }
    }

    pub fn rs_config(&self) -> &CuqdynConfigRs {
        unsafe { &*(self.rs_config as *const CuqdynConfigRs) }
    }

    /// Wraps a checked config. The C pointers go to it, and it does not move.
    fn build(value: CuqdynConfigRs) -> Result<Self, ConfigError> {
        let tolerances = TolerancesC {
            rtol: *value.problem().cvodes_tolerances().rtol(),
            atol_len: value.problem().cvodes_tolerances().atol().len() as i32,
            atol: value.problem().cvodes_tolerances().atol().as_ptr(),
        };

        // Validation has rejected interior NUL bytes.
        let ode_exprs = value
            .problem()
            .ode_expr()
            .iter()
            .map(|a| CString::new(a.as_bytes()).unwrap_or_default())
            .collect::<Vec<CString>>();

        let ode_exprs_c = ode_exprs
            .iter()
            .map(|s| s.as_ptr())
            .collect::<Vec<*const c_char>>();

        let ode_expr = OdeExprC {
            y_count: value.y_count(),
            p_count: value.p_count(),
            exprs: ode_exprs_c.as_ptr(),
        };

        let y0 = match value.problem().y0().as_ref() {
            Some(y0) => Y0C {
                len: y0.len() as i32,
                array: y0.as_ptr(),
            },
            None => Y0C {
                len: 0,
                array: std::ptr::null(),
            },
        };

        let cost = value.options().cost();
        let cost = CostOptionsC {
            residual_model: *cost.residual_model(),
            sigma_len: cost.sigma().as_ref().map_or(0, |s| s.len() as i32),
            sigma: cost
                .sigma()
                .as_ref()
                .map_or(std::ptr::null(), |s| s.as_ptr()),
            sigma_is_known: i32::from(*cost.sigma_is_known()),
            sigma_floor: *cost.sigma_floor(),
            weights_len: cost
                .observed_state_weights()
                .as_ref()
                .map_or(0, |w| w.len() as i32),
            weights: cost
                .observed_state_weights()
                .as_ref()
                .map_or(std::ptr::null(), |w| w.as_ptr()),
        };

        let fim = value.options().fim();
        let fim = FimOptionsC {
            parameterization: *fim.parameterization(),
            relative_ridge: *fim.relative_ridge(),
            rank_tol_factor: *fim.rank_tol_factor(),
            weak_fraction_threshold: *fim.weak_fraction_threshold(),
        };

        let par = value.opt_solver().parallelization().as_ref();
        let parallel = ParallelOptionsC {
            parallel_fits: par.and_then(|p| *p.parallel_fits()).unwrap_or(0),
            sacess_workers: par.and_then(|p| *p.sacess_workers()).unwrap_or(0),
        };

        let c_config = CuqdynConfigC {
            tolerances,
            ode_expr,
            time_scaling: *value.options().time_scaling(),
            y0,
            estimation_initial_condition: *value.options().estimation_initial_condition(),
            alp: *value.options().alp(),
            cost,
            fim,
            parallel,
        };

        let (sacess_conf, sacess_storage) = sacess_conf::build(&value);

        // The heap buffers do not move, so the pointers are still valid.
        let rs_config_ptr = Box::into_raw(Box::new(value));
        let rs_ref: &'static CuqdynConfigRs = unsafe { &*rs_config_ptr };

        let model = match models::build_model(rs_ref) {
            Ok(model) => model,
            Err(e) => {
                unsafe { drop(Box::from_raw(rs_config_ptr)) };
                return Err(ConfigError {
                    file: String::new(),
                    path: e.path,
                    message: e.message,
                });
            }
        };

        Ok(Self {
            model: Some(model),
            rs_config: rs_config_ptr as *const c_void,
            c_config,
            sacess_conf,
            _sacess_storage: sacess_storage,
            _ode_exprs_vec: ode_exprs,
            _ode_exprs_pointers: ode_exprs_c,
        })
    }
}

impl Drop for CuqdynContext {
    fn drop(&mut self) {
        // It borrows the equations from the config, so it goes first.
        self.model = None;
        unsafe {
            drop(Box::from_raw(self.rs_config as *mut CuqdynConfigRs));
        }
    }
}

impl TryFrom<CuqdynConfigRs> for CuqdynContext {
    type Error = ConfigError;

    fn try_from(value: CuqdynConfigRs) -> Result<Self, Self::Error> {
        Self::new_from_config(value)
    }
}

#[cfg(test)]
mod tests {
    use std::{ffi::CStr, slice};

    use super::*;

    #[test]
    fn comparing_rs_struct_to_c_struct_test() {
        for _ in 0..1_000 {
            let config = CuqdynContext::try_from(CuqdynConfigRs::nfkb_expr()).unwrap();

            let rs_config = config.rs_config();
            let c_config = config.c_config();

            // ODE Expr

            assert_eq!(c_config.ode_expr.y_count, rs_config.y_count());
            assert_eq!(c_config.ode_expr.p_count, rs_config.p_count());
            unsafe {
                for (i, e) in slice::from_raw_parts(
                    c_config.ode_expr.exprs,
                    c_config.ode_expr.y_count as usize,
                )
                .iter()
                .map(|p| CStr::from_ptr(*p).to_str().unwrap().to_string())
                .enumerate()
                {
                    assert_eq!(e, rs_config.problem().ode_expr()[i])
                }
            }

            // Tolerances

            assert_eq!(
                c_config.tolerances.atol_len,
                rs_config.problem().cvodes_tolerances().atol().len() as i32
            );
            assert_eq!(
                c_config.tolerances.rtol,
                *rs_config.problem().cvodes_tolerances().rtol()
            );
            unsafe {
                for (i, tol) in slice::from_raw_parts(
                    c_config.tolerances.atol,
                    c_config.tolerances.atol_len as usize,
                )
                .iter()
                .enumerate()
                {
                    assert_eq!(*tol, rs_config.problem().cvodes_tolerances().atol()[i]);
                }
            }

            assert_eq!(
                c_config.estimation_initial_condition,
                *rs_config.options().estimation_initial_condition()
            );

            // Y0

            if c_config.y0.len == 0 {
                assert!(rs_config.problem().y0().is_none())
            } else {
                unsafe {
                    for (i, y0) in
                        slice::from_raw_parts(c_config.y0.array, c_config.y0.len as usize)
                            .iter()
                            .enumerate()
                    {
                        assert_eq!(*y0, rs_config.problem().y0().as_ref().unwrap()[i]);
                    }
                }
            }
        }
    }

    #[test]
    fn lotka_volterra_test() {
        let num_exprs = 2;

        let y = vec![1.0, 1.0];
        let mut ydot = vec![0.0; num_exprs];
        let params = vec![1.0, 2.0, 3.0, 4.0];

        let mut context = CuqdynContext::new_from_config(CuqdynConfigRs::lotka_volterra()).unwrap();

        for _ in 0..10_000 {
            context.eval_f_exprs(0.0, &y, &mut ydot, &params);

            assert_eq!(ydot[0], -1.0);
            assert_eq!(ydot[1], -1.0);
        }
    }

    #[test]
    fn logistic_model_test() {
        let num_exprs = 1;

        let y = vec![1.0];
        let mut ydot = vec![0.0; num_exprs];
        let params = vec![1.0, 100.0];

        let mut context =
            CuqdynContext::new_from_config(CuqdynConfigRs::logistic_growth_expr()).unwrap();

        context.eval_f_exprs(0.0, &y, &mut ydot, &params);
        assert_eq!(ydot[0], 0.99)
    }

    #[test]
    fn div_by_cero() {
        let num_exprs = 1;

        let y = vec![1.0];
        let mut ydot = vec![0.0; num_exprs];
        let params = vec![0.484077, 0.000000]; // p2 is zero to cause division by zero

        let mut context =
            CuqdynContext::new_from_config(CuqdynConfigRs::logistic_growth_expr()).unwrap();

        context.eval_f_exprs(0.0, &y, &mut ydot, &params);

        assert_eq!(ydot[0], 0.0)
    }

    #[test]
    fn every_preset_is_valid() {
        for conf in [
            CuqdynConfigRs::lotka_volterra(),
            CuqdynConfigRs::lotka_volterra_expr(),
            CuqdynConfigRs::alpha_pinene(),
            CuqdynConfigRs::alpha_pinene_expr(),
            CuqdynConfigRs::logistic_growth_expr(),
            CuqdynConfigRs::nfkb_expr(),
            CuqdynConfigRs::nfkb(),
        ] {
            assert_eq!(conf.validate(), Ok(()));
        }
    }

    #[test]
    fn layouts_cover_every_field_in_order() {
        let (size, offsets) = cuqdyn_conf_layout();
        assert_eq!(offsets.len(), 24);
        assert!(offsets.windows(2).all(|w| w[0] < w[1]));
        assert!(*offsets.last().unwrap() < size);

        let (size, offsets) = sacess_conf::layout();
        assert_eq!(offsets.len(), 35);
        assert!(offsets.windows(2).all(|w| w[0] < w[1]));
        assert!(*offsets.last().unwrap() < size);
    }
}
