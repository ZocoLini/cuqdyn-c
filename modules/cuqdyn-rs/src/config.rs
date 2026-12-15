//! The JSON configuration format: structs, parsing and validation.
//!
//! One file holds the model, the UQ settings and the optimiser settings. A
//! second, solver-only file (`-s`) may replace `bounds` and `opt_solver`.
//! Unknown keys are errors, an explicit `null` is an error, and every error
//! names the file and the key path.

use std::{
    convert::TryFrom,
    fmt, fs,
    os::raw::{c_int, c_long},
    path::Path,
};

use getset::Getters;
use serde::{de, Deserialize, Deserializer};

use crate::models::{self, CompiledModel};

// --- Errors -------------------------------------------------------------------

/// A configuration error, printed as `<file>: <key path>: <reason>`.
#[derive(Debug, Clone, PartialEq)]
pub struct ConfigError {
    pub file: String,
    pub path: String,
    pub message: String,
}

impl ConfigError {
    fn new(file: impl Into<String>, path: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            file: file.into(),
            path: path.into(),
            message: message.into(),
        }
    }
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self.file.is_empty(), self.path.is_empty()) {
            (false, false) => write!(f, "{}: {}: {}", self.file, self.path, self.message),
            (false, true) => write!(f, "{}: {}", self.file, self.message),
            (true, false) => write!(f, "{}: {}", self.path, self.message),
            (true, true) => write!(f, "{}", self.message),
        }
    }
}

/// A validation failure before the file name is known.
#[derive(Debug, Clone, PartialEq)]
pub struct Invalid {
    pub path: String,
    pub message: String,
}

fn invalid<T>(path: impl Into<String>, message: impl Into<String>) -> Result<T, Invalid> {
    Err(Invalid {
        path: path.into(),
        message: message.into(),
    })
}

// --- Deserialisation helpers ----------------------------------------------------

/// Beyond 2^53 not every integer has its own double.
const MAX_EXACT_F64_INT: i128 = 1 << 53;

struct IntegralVisitor;

impl de::Visitor<'_> for IntegralVisitor {
    type Value = i128;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("an integral number")
    }

    fn visit_i64<E: de::Error>(self, v: i64) -> Result<i128, E> {
        Ok(i128::from(v))
    }

    fn visit_u64<E: de::Error>(self, v: u64) -> Result<i128, E> {
        Ok(i128::from(v))
    }

    fn visit_f64<E: de::Error>(self, v: f64) -> Result<i128, E> {
        if !v.is_finite() || v.fract() != 0.0 {
            return Err(E::custom(format!("expected an integral number, got {}", v)));
        }
        // Every target type is at most 64 bits wide; anything larger is out of
        // range whatever the key.
        if v.abs() >= 9.3e18 {
            return Err(E::custom(format!("{} is out of range", v)));
        }
        Ok(v as i128)
    }
}

fn integral<'de, D: Deserializer<'de>>(d: D) -> Result<i128, D::Error> {
    d.deserialize_any(IntegralVisitor)
}

/// A C `int` written as any integral JSON number: `3e3` reads as 3000, while
/// `2.5` and out-of-range values are errors rather than truncations.
fn de_int<'de, D: Deserializer<'de>>(d: D) -> Result<c_int, D::Error> {
    let v = integral(d)?;
    c_int::try_from(v).map_err(|_| de::Error::custom(format!("{} does not fit in a C int", v)))
}

/// A C `long`, as `de_int`.
fn de_long<'de, D: Deserializer<'de>>(d: D) -> Result<c_long, D::Error> {
    let v = integral(d)?;
    c_long::try_from(v).map_err(|_| de::Error::custom(format!("{} does not fit in a C long", v)))
}

/// An integral count that sacess stores in a double: it must be exactly
/// representable.
fn de_integral_f64<'de, D: Deserializer<'de>>(d: D) -> Result<f64, D::Error> {
    let v = integral(d)?;
    if v.abs() > MAX_EXACT_F64_INT {
        return Err(de::Error::custom(format!(
            "{} is not exactly representable as a double",
            v
        )));
    }
    Ok(v as f64)
}

/// An optional key whose explicit `null` is an error: omit the key to get
/// the default.
fn not_null<'de, D, T>(d: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(d).map(Some)
}

/// Equations, trimmed as the XML reader trimmed each line.
fn de_trimmed_strings<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    let v = Vec::<String>::deserialize(d)?;
    Ok(v.into_iter().map(|s| s.trim().to_string()).collect())
}

// --- Defaults -----------------------------------------------------------------

fn default_time_scaling() -> f64 {
    1.0
}

fn default_alp() -> f64 {
    0.025
}

fn default_sigma_is_known() -> bool {
    true
}

fn default_sigma_floor() -> f64 {
    1e-12
}

fn default_relative_ridge() -> f64 {
    1e-12
}

fn default_rank_tol_factor() -> f64 {
    100.0
}

fn default_weak_fraction_threshold() -> f64 {
    0.1
}

fn one() -> c_int {
    1
}

fn zero() -> c_int {
    0
}

/// "Use the sacess default": the Fortran merge copies only values >= 0.
fn minus_one() -> c_int {
    -1
}

fn minus_one_f64() -> f64 {
    -1.0
}

/// No value to reach: the lowest finite f64, -DBL_MAX on the C side.
fn no_vtr() -> f64 {
    f64::MIN
}

// --- Model and UQ settings -------------------------------------------------------

/// Residual error model. Mirrors cuqdyn_weight_residuals.m.
///
/// The C side declares the matching struct fields as plain `int` because a C
/// enum has no portable underlying type. `repr(i32)` pins it here instead, so
/// the layout still matches while the value keeps its type.
#[repr(i32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResidualModel {
    #[default]
    None = 0,
    KnownSigma = 1,
    StateWeights = 2,
}

/// FIM parameterization. Mirrors cuqdyn_fim_covariance.m.
#[repr(i32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FimParameterization {
    Natural = 0,
    #[default]
    Log = 1,
}

/// Residual weighting, matching cuqdyn_default_options().cost.
#[derive(Debug, Getters, Deserialize, Clone, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct CostOptions {
    #[get = "pub"]
    pub(crate) residual_model: ResidualModel,
    #[get = "pub"]
    #[serde(deserialize_with = "not_null")]
    pub(crate) sigma: Option<Vec<f64>>,
    #[get = "pub"]
    pub(crate) sigma_is_known: bool,
    #[get = "pub"]
    pub(crate) sigma_floor: f64,
    #[get = "pub"]
    #[serde(deserialize_with = "not_null")]
    pub(crate) observed_state_weights: Option<Vec<f64>>,
}

impl Default for CostOptions {
    fn default() -> Self {
        Self {
            residual_model: ResidualModel::default(),
            sigma: None,
            sigma_is_known: default_sigma_is_known(),
            sigma_floor: default_sigma_floor(),
            observed_state_weights: None,
        }
    }
}

/// FIM covariance settings, matching cuqdyn_default_options().fim.
#[derive(Debug, Getters, Deserialize, Clone, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct FimOptions {
    #[get = "pub"]
    pub(crate) parameterization: FimParameterization,
    #[get = "pub"]
    pub(crate) relative_ridge: f64,
    #[get = "pub"]
    pub(crate) rank_tol_factor: f64,
    #[get = "pub"]
    pub(crate) weak_fraction_threshold: f64,
}

impl Default for FimOptions {
    fn default() -> Self {
        Self {
            parameterization: FimParameterization::default(),
            relative_ridge: default_relative_ridge(),
            rank_tol_factor: default_rank_tol_factor(),
            weak_fraction_threshold: default_weak_fraction_threshold(),
        }
    }
}

#[derive(Debug, Getters, Deserialize, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Tolerances {
    #[get = "pub"]
    pub(crate) rtol: f64,
    #[get = "pub"]
    pub(crate) atol: Vec<f64>,
}

#[derive(Debug, Getters, Deserialize, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct OdeExpr {
    #[get = "pub"]
    #[serde(deserialize_with = "de_int")]
    pub(crate) y_count: i32,
    #[get = "pub"]
    #[serde(deserialize_with = "de_int")]
    pub(crate) p_count: i32,
    /// One equation per state, or a compiled-model identifier as the only
    /// string.
    #[get = "pub"]
    #[serde(deserialize_with = "de_trimmed_strings")]
    pub(crate) expr: Vec<String>,
}

/// Bounds of the parameters, `p_count` each.
#[derive(Debug, Getters, Deserialize, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Bounds {
    #[get = "pub"]
    pub(crate) lb: Vec<f64>,
    #[get = "pub"]
    pub(crate) ub: Vec<f64>,
}

// --- Optimiser settings ------------------------------------------------------------

#[derive(Debug, Getters, Deserialize, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct OptSolver {
    #[get = "pub"]
    pub(crate) run: Run,
    #[get = "pub"]
    pub(crate) method: Method,
    #[get = "pub"]
    #[serde(default, deserialize_with = "not_null")]
    pub(crate) parallelization: Option<Parallelization>,
    /// Starting points, `p_count` values each. Only the first one is warm
    /// started and time scaled by cuqdyn.
    #[get = "pub"]
    pub(crate) init_solutions: Vec<Vec<f64>>,
}

#[derive(Debug, Getters, Deserialize, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Run {
    #[get = "pub"]
    #[serde(default = "one", deserialize_with = "de_int")]
    pub(crate) log_scale: c_int,
    #[get = "pub"]
    #[serde(default = "zero", deserialize_with = "de_int")]
    pub(crate) output: c_int,
    #[get = "pub"]
    #[serde(default = "zero", deserialize_with = "de_int")]
    pub(crate) verbose: c_int,
    #[get = "pub"]
    #[serde(default = "one", deserialize_with = "de_int")]
    pub(crate) local_search: c_int,
    #[get = "pub"]
    pub(crate) stopping_criteria: StoppingCriteria,
}

#[derive(Debug, Getters, Deserialize, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct StoppingCriteria {
    #[get = "pub"]
    #[serde(deserialize_with = "de_integral_f64")]
    pub(crate) maxevaluation: f64,
    /// Seconds; -1 lets sacess use its own limit.
    #[get = "pub"]
    #[serde(default = "minus_one_f64")]
    pub(crate) maxtime: f64,
    /// Stop once the cost reaches this value. It is an absolute threshold on
    /// the cost, so no value is safe when the cost can be negative (a negative
    /// log-likelihood, say). Absent, it is never reached, as in MEIGO without
    /// problem.vtr; -1.7976931348623157e308 writes that out.
    #[get = "pub"]
    #[serde(default = "no_vtr")]
    pub(crate) vtr: f64,
}

/// The optimiser. Whether this build can run it is checked in C.
#[repr(i32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum MethodName {
    /// The sequential eSS (sacess "ScatterSearch").
    #[serde(rename = "eSS_seq")]
    EssSeq = 0,
    /// The self-adaptive cooperative eSS (sacess "saCeSS"), MPI builds only.
    #[serde(rename = "SaCeSS")]
    SaCess = 1,
}

#[derive(Debug, Getters, Deserialize, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Method {
    #[get = "pub"]
    pub(crate) name: MethodName,
    #[get = "pub"]
    #[serde(default)]
    pub(crate) user_options: UserOptions,
    #[get = "pub"]
    #[serde(default)]
    pub(crate) global_options: GlobalOptions,
    #[get = "pub"]
    pub(crate) local_options: LocalOptions,
}

#[derive(Debug, Getters, Deserialize, Clone, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct UserOptions {
    #[get = "pub"]
    pub(crate) prob_bound: f64,
    #[get = "pub"]
    #[serde(deserialize_with = "de_int")]
    pub(crate) nstuck_solution: c_int,
}

impl Default for UserOptions {
    fn default() -> Self {
        Self {
            prob_bound: minus_one_f64(),
            nstuck_solution: minus_one(),
        }
    }
}

#[derive(Debug, Getters, Deserialize, Clone, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct GlobalOptions {
    #[get = "pub"]
    #[serde(deserialize_with = "de_int")]
    pub(crate) dim_ref: c_int,
    #[get = "pub"]
    #[serde(deserialize_with = "de_int")]
    pub(crate) ndiverse: c_int,
    #[get = "pub"]
    #[serde(deserialize_with = "de_int")]
    pub(crate) combination: c_int,
    #[get = "pub"]
    #[serde(deserialize_with = "de_int")]
    pub(crate) n_stuck: c_int,
}

impl Default for GlobalOptions {
    fn default() -> Self {
        Self {
            dim_ref: minus_one(),
            ndiverse: minus_one(),
            combination: minus_one(),
            n_stuck: minus_one(),
        }
    }
}

#[derive(Debug, Getters, Deserialize, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct LocalOptions {
    #[get = "pub"]
    pub(crate) solver: String,
    #[get = "pub"]
    #[serde(default = "minus_one", deserialize_with = "de_int")]
    pub(crate) tol: c_int,
    #[get = "pub"]
    #[serde(deserialize_with = "de_long")]
    pub(crate) evalmax: c_long,
    #[get = "pub"]
    #[serde(default = "minus_one", deserialize_with = "de_int")]
    pub(crate) iterprint: c_int,
    #[get = "pub"]
    #[serde(deserialize_with = "de_int")]
    pub(crate) n1: c_int,
    #[get = "pub"]
    #[serde(deserialize_with = "de_int")]
    pub(crate) n2: c_int,
    #[get = "pub"]
    pub(crate) balance: f64,
    #[get = "pub"]
    #[serde(default, deserialize_with = "not_null")]
    pub(crate) finish: Option<String>,
    #[get = "pub"]
    #[serde(default = "minus_one", deserialize_with = "de_int")]
    pub(crate) bestx: c_int,
}

#[repr(i32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ParallelizationName {
    Cooperative = 0,
    Island = 1,
}

/// saCeSS settings. Every key is required when the block is present: the
/// XML reader had no defaults for them either.
#[derive(Debug, Getters, Deserialize, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Parallelization {
    #[get = "pub"]
    pub(crate) name: ParallelizationName,
    #[get = "pub"]
    #[serde(deserialize_with = "de_int")]
    pub(crate) reception_threshold: c_int,
    #[get = "pub"]
    #[serde(deserialize_with = "de_int")]
    pub(crate) evals_threshold: c_int,
    #[get = "pub"]
    #[serde(rename = "mult_num_sendSol", deserialize_with = "de_int")]
    pub(crate) mult_num_send_sol: c_int,
    #[get = "pub"]
    #[serde(rename = "minimum_num_sendSol", deserialize_with = "de_int")]
    pub(crate) minimum_num_send_sol: c_int,
    #[get = "pub"]
    pub(crate) migration_max_time: f64,
}

// --- The whole file --------------------------------------------------------------

#[derive(Debug, Getters, Deserialize, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CuqdynConfigRs {
    /// Example name, used in messages.
    #[get = "pub"]
    #[serde(default)]
    pub(crate) name: String,
    /// Free text; read and ignored.
    #[get = "pub"]
    #[serde(default)]
    pub(crate) description: String,
    #[get = "pub"]
    pub(crate) tolerances: Tolerances,
    #[get = "pub"]
    pub(crate) ode_expr: OdeExpr,
    #[get = "pub"]
    #[serde(default = "default_time_scaling")]
    pub(crate) time_scaling: f64,
    #[get = "pub"]
    #[serde(default, deserialize_with = "not_null")]
    pub(crate) y0: Option<Vec<f64>>,
    #[get = "pub"]
    #[serde(default = "default_alp")]
    pub(crate) alp: f64,
    #[get = "pub"]
    #[serde(default)]
    pub(crate) cost: CostOptions,
    #[get = "pub"]
    #[serde(default)]
    pub(crate) fim: FimOptions,
    #[get = "pub"]
    pub(crate) bounds: Bounds,
    #[get = "pub"]
    pub(crate) opt_solver: OptSolver,
}

/// The `-s` file: only the optimiser settings, which replace those of the
/// main file. `name` and `description` are accepted and ignored.
#[derive(Debug, Deserialize, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SolverFile {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub bounds: Bounds,
    pub opt_solver: OptSolver,
}

// --- Parsing ---------------------------------------------------------------------

const LOCAL_SOLVERS: [&str; 2] = ["dhc", "nl2sol.dn2fb"];

fn read_file(file: &str) -> Result<String, ConfigError> {
    let text = fs::read_to_string(Path::new(file))
        .map_err(|e| ConfigError::new(file, "", format!("unable to read the file: {}", e)))?;
    if text.trim_start().starts_with('<') {
        return Err(ConfigError::new(
            file,
            "",
            "XML configuration files are no longer supported; convert with \
             scripts/config_xml2json.py",
        ));
    }
    Ok(text)
}

/// Parses one JSON document into `T`, with the key path in every error and
/// nothing allowed after the document.
pub fn parse_str<T: for<'de> Deserialize<'de>>(file: &str, text: &str) -> Result<T, ConfigError> {
    let mut de = serde_json::Deserializer::from_str(text);
    let value: T = serde_path_to_error::deserialize(&mut de).map_err(|e| {
        let path = e.path().to_string();
        let path = if path == "." { String::new() } else { path };
        ConfigError::new(file, path, e.into_inner().to_string())
    })?;
    de.end()
        .map_err(|e| ConfigError::new(file, "", e.to_string()))?;
    Ok(value)
}

impl CuqdynConfigRs {
    /// Reads `config` and, when given, the solver-only `solver_override`,
    /// then validates the result.
    pub fn from_files(config: &str, solver_override: Option<&str>) -> Result<Self, ConfigError> {
        let mut conf: Self = parse_str(config, &read_file(config)?)?;
        let mut source = config.to_string();
        if let Some(solver) = solver_override {
            let s: SolverFile = parse_str(solver, &read_file(solver)?)?;
            conf.bounds = s.bounds;
            conf.opt_solver = s.opt_solver;
            source = format!("{} + {}", config, solver);
        }
        conf.validate()
            .map_err(|e| ConfigError::new(source, e.path, e.message))?;
        Ok(conf)
    }

    /// Checks every rule that needs no data. The data-dependent checks
    /// (lengths of sigma and of the weights against the observed states, the
    /// state count of the data file) are done in C once the data is read.
    pub fn validate(&self) -> Result<(), Invalid> {
        self.validate_model()?;
        self.validate_uq()?;
        self.validate_bounds()?;
        self.validate_opt_solver()?;
        // Last, as it is the costliest check and needs sane counts.
        models::build_model(self)?;
        Ok(())
    }

    fn validate_model(&self) -> Result<(), Invalid> {
        let o = &self.ode_expr;
        if o.y_count <= 0 {
            return invalid(
                "ode_expr.y_count",
                format!("must be > 0, got {}", o.y_count),
            );
        }
        if o.p_count <= 0 {
            return invalid(
                "ode_expr.p_count",
                format!("must be > 0, got {}", o.p_count),
            );
        }
        check_strings("name", std::slice::from_ref(&self.name))?;
        check_strings("description", std::slice::from_ref(&self.description))?;
        if o.expr.is_empty() {
            return invalid("ode_expr.expr", "must not be empty");
        }
        for (i, e) in o.expr.iter().enumerate() {
            if e.is_empty() {
                return invalid(format!("ode_expr.expr[{}]", i), "empty expression");
            }
            if e.contains('\0') {
                return invalid(format!("ode_expr.expr[{}]", i), "contains a NUL byte");
            }
        }
        let compiled: Vec<(usize, CompiledModel)> = o
            .expr
            .iter()
            .enumerate()
            .filter_map(|(i, e)| CompiledModel::from_identifier(e).map(|m| (i, m)))
            .collect();
        match compiled.first() {
            Some(&(i, model)) => {
                if o.expr.len() != 1 {
                    return invalid(
                        format!("ode_expr.expr[{}]", i),
                        format!(
                            "{:?} is a compiled-model identifier and must be the only string",
                            o.expr[i]
                        ),
                    );
                }
                let (y, p) = model.dims();
                if o.y_count != y || o.p_count != p {
                    return invalid(
                        "ode_expr",
                        format!(
                            "the compiled model {:?} has y_count {} and p_count {}, got {} and {}",
                            o.expr[0], y, p, o.y_count, o.p_count
                        ),
                    );
                }
            }
            None => {
                if o.expr.len() != o.y_count as usize {
                    return invalid(
                        "ode_expr.expr",
                        format!("{} equations for y_count {}", o.expr.len(), o.y_count),
                    );
                }
            }
        }
        let n = o.y_count as usize;
        if self.tolerances.atol.len() != n {
            return invalid(
                "tolerances.atol",
                format!(
                    "length {} differs from y_count {}",
                    self.tolerances.atol.len(),
                    n
                ),
            );
        }
        if self.time_scaling <= 0.0 {
            return invalid(
                "time_scaling",
                format!("must be > 0, got {}", self.time_scaling),
            );
        }
        if let Some(y0) = &self.y0 {
            if y0.len() != n {
                return invalid(
                    "y0",
                    format!("length {} differs from y_count {}", y0.len(), n),
                );
            }
        }
        Ok(())
    }

    fn validate_uq(&self) -> Result<(), Invalid> {
        if self.alp <= 0.0 || self.alp >= 0.5 {
            return invalid(
                "alp",
                format!("must satisfy 0 < alp < 0.5, got {}", self.alp),
            );
        }
        let c = &self.cost;
        match c.residual_model {
            ResidualModel::KnownSigma => match &c.sigma {
                None => return invalid("cost.sigma", "required by residual_model known_sigma"),
                Some(s) if s.is_empty() => return invalid("cost.sigma", "must not be empty"),
                Some(s) => {
                    for (i, v) in s.iter().enumerate() {
                        if !v.is_finite() || *v <= 0.0 {
                            return invalid(
                                format!("cost.sigma[{}]", i),
                                format!("must be finite and > 0, got {}", v),
                            );
                        }
                    }
                }
            },
            ResidualModel::StateWeights => match &c.observed_state_weights {
                None => {
                    return invalid(
                        "cost.observed_state_weights",
                        "required by residual_model state_weights",
                    )
                }
                Some(w) if w.is_empty() => {
                    return invalid("cost.observed_state_weights", "must not be empty")
                }
                Some(w) => {
                    for (i, v) in w.iter().enumerate() {
                        if !v.is_finite() {
                            return invalid(
                                format!("cost.observed_state_weights[{}]", i),
                                format!("must be finite, got {}", v),
                            );
                        }
                    }
                }
            },
            ResidualModel::None => {}
        }
        Ok(())
    }

    fn validate_bounds(&self) -> Result<(), Invalid> {
        let p = self.ode_expr.p_count as usize;
        let b = &self.bounds;
        if b.lb.len() != p {
            return invalid(
                "bounds.lb",
                format!("length {} differs from p_count {}", b.lb.len(), p),
            );
        }
        if b.ub.len() != p {
            return invalid(
                "bounds.ub",
                format!("length {} differs from p_count {}", b.ub.len(), p),
            );
        }
        for i in 0..p {
            if b.lb[i] > b.ub[i] {
                return invalid(
                    format!("bounds.lb[{}]", i),
                    format!("{} is greater than ub {}", b.lb[i], b.ub[i]),
                );
            }
        }
        Ok(())
    }

    fn validate_opt_solver(&self) -> Result<(), Invalid> {
        let os = &self.opt_solver;
        let run = &os.run;
        let r = "opt_solver.run";
        for (key, v) in [
            ("log_scale", run.log_scale),
            ("output", run.output),
            ("verbose", run.verbose),
        ] {
            if v != 0 && v != 1 {
                return invalid(
                    format!("{}.{}", r, key),
                    format!("must be 0 or 1, got {}", v),
                );
            }
        }
        if run.output == 1 && run.verbose != 1 {
            return invalid(
                format!("{}.output", r),
                "output 1 requires verbose 1 (sacess exits silently otherwise)",
            );
        }
        if run.local_search != 1 {
            return invalid(
                format!("{}.local_search", r),
                format!("must be 1 (sacess requires it), got {}", run.local_search),
            );
        }
        let sc = &run.stopping_criteria;
        let s = "opt_solver.run.stopping_criteria";
        if sc.maxevaluation <= 0.0 {
            return invalid(
                format!("{}.maxevaluation", s),
                format!("must be > 0, got {}", sc.maxevaluation),
            );
        }
        if sc.maxtime <= 0.0 && sc.maxtime != -1.0 {
            return invalid(
                format!("{}.maxtime", s),
                format!("must be > 0 or -1, got {}", sc.maxtime),
            );
        }

        let m = &os.method;
        let g = "opt_solver.method.global_options";
        let c = m.global_options.combination;
        if c != -1 && c != 1 && c != 2 {
            return invalid(
                format!("{}.combination", g),
                format!("must be 1 or 2, got {}", c),
            );
        }
        let lo = &m.local_options;
        let l = "opt_solver.method.local_options";
        check_local_solver(&format!("{}.solver", l), &lo.solver)?;
        if lo.evalmax <= 0 {
            return invalid(
                format!("{}.evalmax", l),
                format!("must be > 0, got {}", lo.evalmax),
            );
        }
        if lo.n1 < 0 {
            return invalid(format!("{}.n1", l), format!("must be >= 0, got {}", lo.n1));
        }
        if lo.n2 < 1 {
            return invalid(format!("{}.n2", l), format!("must be >= 1, got {}", lo.n2));
        }
        if lo.balance < 0.0 || lo.balance > 1.0 {
            return invalid(
                format!("{}.balance", l),
                format!("must satisfy 0 <= balance <= 1, got {}", lo.balance),
            );
        }
        if !matches!(lo.tol, -1 | 1 | 2 | 3) {
            return invalid(
                format!("{}.tol", l),
                format!("must be 1, 2 or 3, got {}", lo.tol),
            );
        }
        if let Some(finish) = &lo.finish {
            check_local_solver(&format!("{}.finish", l), finish)?;
        }

        if let Some(par) = &os.parallelization {
            let pp = "opt_solver.parallelization";
            for (key, v) in [
                ("reception_threshold", par.reception_threshold),
                ("evals_threshold", par.evals_threshold),
                ("mult_num_sendSol", par.mult_num_send_sol),
                ("minimum_num_sendSol", par.minimum_num_send_sol),
            ] {
                if v < 0 {
                    return invalid(
                        format!("{}.{}", pp, key),
                        format!("must be >= 0, got {}", v),
                    );
                }
            }
            if par.migration_max_time < 0.0 {
                return invalid(
                    format!("{}.migration_max_time", pp),
                    format!("must be >= 0, got {}", par.migration_max_time),
                );
            }
        }

        let p = self.ode_expr.p_count as usize;
        let pts = &os.init_solutions;
        if pts.is_empty() {
            return invalid("opt_solver.init_solutions", "needs at least one point");
        }
        if pts.len() > 1 && self.time_scaling != 1.0 {
            return invalid(
                "opt_solver.init_solutions",
                "only one point is allowed when time_scaling is not 1, since only the first \
                 one is scaled",
            );
        }
        for (k, x) in pts.iter().enumerate() {
            if x.len() != p {
                return invalid(
                    format!("opt_solver.init_solutions[{}]", k),
                    format!("length {} differs from p_count {}", x.len(), p),
                );
            }
            for (i, v) in x.iter().enumerate() {
                if *v < self.bounds.lb[i] || *v > self.bounds.ub[i] {
                    return invalid(
                        format!("opt_solver.init_solutions[{}][{}]", k, i),
                        format!(
                            "{} is outside the bounds [{}, {}]",
                            v, self.bounds.lb[i], self.bounds.ub[i]
                        ),
                    );
                }
            }
        }
        Ok(())
    }
}

fn check_strings(path: &str, strings: &[String]) -> Result<(), Invalid> {
    for s in strings {
        if s.contains('\0') {
            return invalid(path, "contains a NUL byte");
        }
    }
    Ok(())
}

fn check_local_solver(path: &str, solver: &str) -> Result<(), Invalid> {
    if solver == "nl2sol.dn2gb" {
        return invalid(
            path,
            "nl2sol.dn2gb needs an analytic Jacobian, which cuqdyn does not provide; use \
             nl2sol.dn2fb",
        );
    }
    if !LOCAL_SOLVERS.contains(&solver) {
        return invalid(
            path,
            format!("must be one of {:?}, got {:?}", LOCAL_SOLVERS, solver),
        );
    }
    if solver.contains('\0') {
        return invalid(path, "contains a NUL byte");
    }
    Ok(())
}

// --- Presets, for tests and benches ---------------------------------------------

impl CuqdynConfigRs {
    /// Minimal valid optimiser settings for `p` parameters in [0, 1].
    fn preset_solver(p: usize) -> (Bounds, OptSolver) {
        let bounds = Bounds {
            lb: vec![0.0; p],
            ub: vec![1.0; p],
        };
        let opt_solver = OptSolver {
            run: Run {
                log_scale: 1,
                output: 0,
                verbose: 0,
                local_search: 1,
                stopping_criteria: StoppingCriteria {
                    maxevaluation: 1000.0,
                    maxtime: -1.0,
                    vtr: f64::MIN,
                },
            },
            method: Method {
                name: MethodName::EssSeq,
                user_options: UserOptions::default(),
                global_options: GlobalOptions::default(),
                local_options: LocalOptions {
                    solver: "dhc".to_string(),
                    tol: 2,
                    evalmax: 100,
                    iterprint: 0,
                    n1: 1,
                    n2: 10,
                    balance: 0.25,
                    finish: None,
                    bestx: -1,
                },
            },
            parallelization: None,
            init_solutions: vec![vec![0.5; p]],
        };
        (bounds, opt_solver)
    }

    fn preset(
        rtol: f64,
        y_count: i32,
        p_count: i32,
        expr: &[&str],
        time_scaling: f64,
        y0: Option<Vec<f64>>,
    ) -> Self {
        let (bounds, opt_solver) = Self::preset_solver(p_count as usize);
        Self {
            name: String::new(),
            description: String::new(),
            tolerances: Tolerances {
                rtol,
                atol: vec![1e-8; y_count as usize],
            },
            ode_expr: OdeExpr {
                y_count,
                p_count,
                expr: expr.iter().map(|s| s.to_string()).collect(),
            },
            time_scaling,
            y0,
            alp: default_alp(),
            cost: CostOptions::default(),
            fim: FimOptions::default(),
            bounds,
            opt_solver,
        }
    }

    pub fn lotka_volterra() -> Self {
        Self::preset(1e-8, 2, 4, &["lotka-volterra"], 1.0, None)
    }

    pub fn lotka_volterra_expr() -> Self {
        Self::preset(
            1e-8,
            2,
            4,
            &["y0 * (p0 - p1 * y1)", "y1 * (p2 * y0 - p3)"],
            1.0,
            None,
        )
    }

    pub fn alpha_pinene() -> Self {
        Self::preset(1e-8, 5, 5, &["alpha-pinene"], 1.0, None)
    }

    pub fn alpha_pinene_expr() -> Self {
        Self::preset(
            1e-8,
            5,
            5,
            &[
                "-(p0 + p1) * y0",
                "p0 * y0",
                "p1 * y0 - (p2 + p3) * y2 + p4 * y4",
                "p2 * y2",
                "p3 * y2 - p4 * y4",
            ],
            1.0,
            None,
        )
    }

    pub fn logistic_growth_expr() -> Self {
        Self::preset(1e-8, 1, 2, &["p0 * y0 * (1 - y0 / p1)"], 1.0, None)
    }

    fn nfkb_y0() -> Vec<f64> {
        vec![
            0.200000, 0.000000, 0.000000, 0.000000, 0.000000, 0.000316, 0.002296, 0.004783,
            0.000003, 0.002507, 0.003436, 0.000003, 0.060000, 0.000079, 0.000003,
        ]
    }

    pub fn nfkb_expr() -> Self {
        Self::preset(
            1e-8,
            15,
            29,
            &[
                "p19 - p20 * y0 - p16 * y0",
                "p16 * y0 - p18 * y1 - p17 * y1 * y7 - p20 * y1 - p1 * y1 * y9 + p2 * y3 - p3 * y1 * y12 + p4 * y4",
                "p18 * y1 + p17 * y1 * y7 - p20 * y2",
                "p1 * y1 * y9 - p2 * y3",
                "p3 * y1 * y12 - p4 * y4",
                "p10 * y12 - p0 * y5 * y9 + p4 * y4 - p22 * y5",
                "p22 * p21 * y5 - p0 * y10 * y6",
                "p14 * y8 - p15 * y7",
                "p12 + p11 * y6 - p13 * y8",
                "-p1 * y1 * y9 - p0 * y9 * y5 + p8 * y11 - p9 * y9 - p24 * y9 + p25 * y10",
                "-p0 * y10 * y6 + p24 * p21 * y9 - p25 * p21 * y10",
                "p6 + p5 * y6 - p7 * y11",
                "p0 * y9 * y5 - p10 * y12 - p3 * y1 * y12 + p23 * y13",
                "p0 * y10 * y6 - p23 * p21 * y13",
                "p27 + p26 * y6 - p28 * y14",
            ],
            0.001,
            Some(Self::nfkb_y0()),
        )
    }

    pub fn nfkb() -> Self {
        Self::preset(1e-8, 15, 29, &["nfkb"], 0.001, Some(Self::nfkb_y0()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    const BASE: &str = r#"{
      "name": "test",
      "tolerances": { "rtol": 1e-6, "atol": [1e-8, 1e-8] },
      "ode_expr": { "y_count": 2, "p_count": 4,
                    "expr": ["(p0 - p1 * y1) * y0", "(p2 * y0 - p3) * y1"] },
      "alp": 0.025,
      "cost": { "residual_model": "known_sigma", "sigma": [2.5], "sigma_is_known": true },
      "bounds": { "lb": [0.1, 0.004, 0.004, 0.1], "ub": [1.0, 0.04, 0.04, 1.0] },
      "opt_solver": {
        "run": { "log_scale": 1, "output": 0, "verbose": 1, "local_search": 1,
                 "stopping_criteria": { "maxevaluation": 2000, "maxtime": 1e10 } },
        "method": { "name": "eSS_seq",
                    "local_options": { "solver": "dhc", "tol": 2, "evalmax": 400,
                                       "iterprint": 0, "n1": 1, "n2": 10, "balance": 0.25 } },
        "parallelization": { "name": "cooperative", "reception_threshold": 1,
                             "evals_threshold": 1000, "mult_num_sendSol": 10,
                             "minimum_num_sendSol": 20, "migration_max_time": 10 },
        "init_solutions": [[0.4, 0.016, 0.016, 0.4]]
      }
    }"#;

    fn base() -> Value {
        serde_json::from_str(BASE).unwrap()
    }

    /// Sets `path` (dotted, with numeric segments for arrays) to `v`, or
    /// removes the key when `v` is None.
    fn edit(mut doc: Value, path: &str, v: Option<Value>) -> Value {
        let keys: Vec<&str> = path.split('.').collect();
        let (last, parents) = keys.split_last().unwrap();
        let mut cur = &mut doc;
        for k in parents {
            cur = match k.parse::<usize>() {
                Ok(i) => &mut cur[i],
                Err(_) => cur.get_mut(*k).unwrap(),
            };
        }
        match v {
            Some(v) => match last.parse::<usize>() {
                Ok(i) => cur[i] = v,
                Err(_) => {
                    cur.as_object_mut().unwrap().insert(last.to_string(), v);
                }
            },
            None => {
                cur.as_object_mut().unwrap().remove(*last);
            }
        }
        doc
    }

    fn load(doc: &Value) -> Result<CuqdynConfigRs, ConfigError> {
        let conf: CuqdynConfigRs = parse_str("t.json", &doc.to_string())?;
        conf.validate()
            .map_err(|e| ConfigError::new("t.json", e.path, e.message))?;
        Ok(conf)
    }

    fn err(doc: Value) -> ConfigError {
        load(&doc).unwrap_err()
    }

    fn assert_err(doc: Value, path: &str, needle: &str) {
        let e = err(doc);
        assert_eq!(e.path, path, "{}", e);
        assert!(e.message.contains(needle), "{}", e);
    }

    #[test]
    fn base_is_valid() {
        let conf = load(&base()).unwrap();
        assert_eq!(*conf.opt_solver.method.local_options.evalmax(), 400);
        assert_eq!(
            *conf.opt_solver.run.stopping_criteria.maxevaluation(),
            2000.0
        );
    }

    // The XML tests, ported.

    #[test]
    fn enum_options_come_from_their_strings() {
        let doc = edit(
            base(),
            "fim",
            Some(json!({ "parameterization": "natural" })),
        );
        let conf = load(&doc).unwrap();
        assert_eq!(*conf.cost().residual_model(), ResidualModel::KnownSigma);
        assert_eq!(*conf.fim().parameterization(), FimParameterization::Natural);
    }

    #[test]
    fn enum_options_default_when_absent() {
        let doc = edit(base(), "cost", None);
        let conf = load(&doc).unwrap();
        assert_eq!(*conf.cost().residual_model(), ResidualModel::None);
        assert_eq!(*conf.fim().parameterization(), FimParameterization::Log);
        assert_eq!(*conf.alp(), 0.025);
        assert_eq!(*conf.time_scaling(), 1.0);
    }

    #[test]
    fn unknown_enum_option_is_an_error() {
        let e = err(edit(
            base(),
            "fim",
            Some(json!({ "parameterization": "asd" })),
        ));
        assert_eq!(e.path, "fim.parameterization");
        assert!(e.message.contains("asd"), "{}", e);
    }

    #[test]
    fn compiled_model_identifier_is_kept_alone() {
        let doc = edit(
            edit(
                edit(base(), "ode_expr.expr", Some(json!([" alpha-pinene "]))),
                "ode_expr.y_count",
                Some(json!(5)),
            ),
            "ode_expr.p_count",
            Some(json!(5)),
        );
        let doc = edit(
            doc,
            "tolerances.atol",
            Some(json!([1e-8, 1e-8, 1e-8, 1e-8, 1e-8])),
        );
        let doc = edit(
            doc,
            "bounds",
            Some(json!({ "lb": [0, 0, 0, 0, 0], "ub": [1, 1, 1, 1, 1] })),
        );
        let doc = edit(
            doc,
            "opt_solver.init_solutions",
            Some(json!([[1, 1, 1, 1, 1]])),
        );
        let conf = load(&doc).unwrap();
        assert_eq!(conf.ode_expr().expr(), &vec!["alpha-pinene".to_string()]);
    }

    #[test]
    fn nfkb_identifier_survives_trimming() {
        let conf = CuqdynConfigRs::nfkb();
        let mut doc: Value = serde_json::from_str(BASE).unwrap();
        doc = edit(
            doc,
            "ode_expr",
            Some(json!({ "y_count": 15, "p_count": 29, "expr": [" nfkb "] })),
        );
        doc = edit(doc, "tolerances.atol", Some(json!(vec![1e-8; 15])));
        doc = edit(
            doc,
            "bounds",
            Some(json!({ "lb": vec![0.0; 29], "ub": vec![1.0; 29] })),
        );
        doc = edit(
            doc,
            "opt_solver.init_solutions",
            Some(json!([vec![0.5; 29]])),
        );
        doc = edit(doc, "time_scaling", Some(json!(0.001)));
        doc = edit(doc, "y0", Some(json!(conf.y0().clone().unwrap())));
        let loaded = load(&doc).unwrap();
        assert_eq!(loaded.ode_expr().expr(), conf.ode_expr().expr());
        assert_eq!(loaded.y0(), conf.y0());
        assert_eq!(*loaded.time_scaling(), 0.001);
    }

    #[test]
    fn logistic_equation_is_kept() {
        let doc = edit(
            edit(
                base(),
                "ode_expr",
                Some(
                    json!({ "y_count": 1, "p_count": 2, "expr": ["  p0 * y0 * (1 - y0 / p1)  "] }),
                ),
            ),
            "tolerances.atol",
            Some(json!([1e-8])),
        );
        let doc = edit(doc, "bounds", Some(json!({ "lb": [0, 0], "ub": [1, 200] })));
        let doc = edit(doc, "opt_solver.init_solutions", Some(json!([[0.5, 150]])));
        let conf = load(&doc).unwrap();
        assert_eq!(
            conf.ode_expr().expr(),
            &vec!["p0 * y0 * (1 - y0 / p1)".to_string()]
        );
    }

    // Parsing rules.

    #[test]
    fn unknown_keys_are_rejected_everywhere() {
        for path in [
            "extra",
            "tolerances.extra",
            "ode_expr.extra",
            "cost.extra",
            "bounds.extra",
            "opt_solver.extra",
            "opt_solver.run.extra",
            "opt_solver.run.stopping_criteria.extra",
            "opt_solver.method.extra",
            "opt_solver.method.local_options.extra",
            "opt_solver.parallelization.extra",
        ] {
            let e = err(edit(base(), path, Some(json!(1))));
            assert!(
                e.message.contains("unknown field `extra`"),
                "{}: {}",
                path,
                e
            );
        }
        let e = err(edit(base(), "fim", Some(json!({ "ridge": 1 }))));
        assert!(e.message.contains("unknown field `ridge`"), "{}", e);
        let e = err(edit(
            base(),
            "opt_solver.method.user_options",
            Some(json!({ "weight": 1 })),
        ));
        assert!(e.message.contains("unknown field `weight`"), "{}", e);
        let e = err(edit(
            base(),
            "opt_solver.method.global_options",
            Some(json!({ "tolf": 1 })),
        ));
        assert!(e.message.contains("unknown field `tolf`"), "{}", e);
    }

    #[test]
    fn explicit_null_is_rejected() {
        for path in [
            "y0",
            "alp",
            "cost",
            "cost.sigma",
            "fim",
            "opt_solver.parallelization",
            "opt_solver.method.local_options.finish",
            "opt_solver.method.local_options.tol",
            "opt_solver.run.verbose",
        ] {
            let e = err(edit(base(), path, Some(Value::Null)));
            assert!(e.message.contains("null"), "{}: {}", path, e);
        }
    }

    #[test]
    fn required_keys_are_reported_missing() {
        for (path, key) in [
            ("tolerances", "tolerances"),
            ("bounds", "bounds"),
            ("opt_solver", "opt_solver"),
            ("opt_solver.init_solutions", "init_solutions"),
            (
                "opt_solver.run.stopping_criteria.maxevaluation",
                "maxevaluation",
            ),
            ("opt_solver.method.name", "name"),
            ("opt_solver.method.local_options.solver", "solver"),
            ("opt_solver.method.local_options.evalmax", "evalmax"),
            ("opt_solver.method.local_options.n1", "n1"),
            ("opt_solver.method.local_options.n2", "n2"),
            ("opt_solver.method.local_options.balance", "balance"),
            (
                "opt_solver.parallelization.evals_threshold",
                "evals_threshold",
            ),
        ] {
            let e = err(edit(base(), path, None));
            assert!(
                e.message.contains(&format!("missing field `{}`", key)),
                "{}: {}",
                path,
                e
            );
        }
    }

    #[test]
    fn integral_keys_accept_integral_floats_only() {
        let doc = edit(
            base(),
            "opt_solver.method.local_options.evalmax",
            Some(json!(4e2)),
        );
        assert_eq!(
            *load(&doc)
                .unwrap()
                .opt_solver
                .method
                .local_options
                .evalmax(),
            400
        );
        let doc: Value = serde_json::from_str(
            &BASE.replace("\"maxevaluation\": 2000", "\"maxevaluation\": 3e3"),
        )
        .unwrap();
        assert_eq!(
            *load(&doc)
                .unwrap()
                .opt_solver
                .run
                .stopping_criteria
                .maxevaluation(),
            3000.0
        );
        assert_err(
            edit(
                base(),
                "opt_solver.method.local_options.n2",
                Some(json!(2.5)),
            ),
            "opt_solver.method.local_options.n2",
            "integral",
        );
        assert_err(
            edit(
                base(),
                "opt_solver.method.local_options.n2",
                Some(json!("x")),
            ),
            "opt_solver.method.local_options.n2",
            "integral number",
        );
        assert_err(
            edit(
                base(),
                "opt_solver.method.local_options.n2",
                Some(json!(3_000_000_000u64)),
            ),
            "opt_solver.method.local_options.n2",
            "does not fit in a C int",
        );
        assert_err(
            edit(
                base(),
                "opt_solver.run.stopping_criteria.maxevaluation",
                Some(json!(9_007_199_254_740_993u64)),
            ),
            "opt_solver.run.stopping_criteria.maxevaluation",
            "exactly representable",
        );
        assert_err(
            edit(base(), "ode_expr.y_count", Some(json!(2.0001))),
            "ode_expr.y_count",
            "integral",
        );
    }

    #[test]
    fn syntax_errors_carry_line_and_column() {
        let e =
            parse_str::<CuqdynConfigRs>("t.json", "{\n  \"name\": \"x\",\n  oops\n}").unwrap_err();
        assert!(e.message.contains("line 3"), "{}", e);
        let e = parse_str::<CuqdynConfigRs>("t.json", &format!("{} {{}}", BASE)).unwrap_err();
        assert!(e.message.contains("trailing"), "{}", e);
    }

    // Validation rules, one test each.

    #[test]
    fn counts_must_be_positive() {
        assert_err(
            edit(base(), "ode_expr.y_count", Some(json!(0))),
            "ode_expr.y_count",
            "> 0",
        );
        assert_err(
            edit(base(), "ode_expr.p_count", Some(json!(-1))),
            "ode_expr.p_count",
            "> 0",
        );
    }

    #[test]
    fn equations_match_y_count() {
        assert_err(
            edit(base(), "ode_expr.expr", Some(json!(["p0 * y0"]))),
            "ode_expr.expr",
            "1 equations for y_count 2",
        );
        assert_err(
            edit(base(), "ode_expr.expr", Some(json!(["p0 * y0", "  "]))),
            "ode_expr.expr[1]",
            "empty",
        );
    }

    #[test]
    fn identifier_must_be_alone_and_match_dims() {
        assert_err(
            edit(
                base(),
                "ode_expr.expr",
                Some(json!(["lotka-volterra", "p0"])),
            ),
            "ode_expr.expr[0]",
            "only string",
        );
        let doc = edit(base(), "ode_expr.expr", Some(json!(["nfkb"])));
        assert_err(doc, "ode_expr", "y_count 15 and p_count 29");
    }

    #[test]
    fn equations_must_compile() {
        assert_err(
            edit(
                base(),
                "ode_expr.expr",
                Some(json!(["p0 * y0", "p0 * * y1"])),
            ),
            "ode_expr.expr[1]",
            "unexpected character",
        );
    }

    #[test]
    fn bad_equations_are_rejected() {
        // base() has two states and four parameters.
        for (expr, reason) in [
            ("p7 * y0", "unknown variable \"p7\""),
            ("p0 * y2", "unknown variable \"y2\""),
            ("p0 * zz", "unknown variable \"zz\""),
            ("p * y0", "unknown variable \"p\""),
            ("P0 * y0", "unknown variable \"P0\""),
            ("p_0 * y0", "unknown variable \"p_0\""),
            ("p01 * y0", "unknown variable \"p01\""),
            ("p256 * y0", "unknown variable \"p256\""),
            ("p0 * t", "unknown variable \"t\""),
            ("_ * y0", "unknown variable \"_\""),
            ("p0 * exp(y0)", "functions are not supported"),
            ("(p0 * y0", "'(' is never closed"),
            ("p0 * y0) + y1", "')' without its '('"),
            ("(p0 * y0]", "']' without its '['"),
            ("p0 * y0 ^ -1", "needs parentheses"),
            ("p0 ^^ -1", "needs parentheses"),
            ("1e-3 * y0", "numbers with an exponent"),
            ("1.2.3 * y0", "\"1.2.3\" is not a number"),
            (". * y0", "\".\" is not a number"),
            ("p0 *", "missing operand or operator"),
            ("p0, y0", "missing operand or operator"),
            (" ", "empty expression"),
            ("p0 y0", "unexpected character"),
            ("p0 * y0 $", "unexpected character"),
            ("p0 * \u{3b1}", "unexpected character"),
        ] {
            assert_err(
                edit(base(), "ode_expr.expr", Some(json!(["p0 * y0", expr]))),
                "ode_expr.expr[1]",
                reason,
            );
        }
    }

    #[test]
    fn good_equations_are_accepted() {
        // Some of them are not finite at p = y = 0, which is not an error.
        for expr in [
            "p0 * y0 ^ (-1)",
            "-y0 ^ 2 + [p0 - p3] * -y1",
            "p0 / y0",
            ".5 * y0 - 2. * p1",
            "0",
        ] {
            let doc = edit(base(), "ode_expr.expr", Some(json!(["p0 * y0", expr])));
            if let Err(e) = load(&doc) {
                panic!("{}: {}", expr, e);
            }
        }
    }

    #[test]
    fn equation_indices_have_a_limit() {
        let mut doc = base();
        doc["ode_expr"]["p_count"] = json!(300);
        doc["ode_expr"]["expr"] = json!(["p255 * y0", "p256 * y1"]);
        doc["bounds"] = json!({ "lb": vec![0.1; 300], "ub": vec![1.0; 300] });
        doc["opt_solver"]["init_solutions"] = json!([vec![0.5; 300]]);
        assert_err(doc, "ode_expr.expr[1]", "indices up to 255");
    }

    #[test]
    fn nul_bytes_are_rejected() {
        assert_err(
            edit(base(), "ode_expr.expr", Some(json!(["p0 * y0", "p1\u{0}"]))),
            "ode_expr.expr[1]",
            "NUL",
        );
    }

    #[test]
    fn atol_and_y0_match_y_count() {
        assert_err(
            edit(base(), "tolerances.atol", Some(json!([1e-8]))),
            "tolerances.atol",
            "y_count 2",
        );
        assert_err(
            edit(base(), "y0", Some(json!([1, 2, 3]))),
            "y0",
            "y_count 2",
        );
    }

    #[test]
    fn time_scaling_and_alp_ranges() {
        assert_err(
            edit(base(), "time_scaling", Some(json!(0))),
            "time_scaling",
            "> 0",
        );
        assert_err(
            edit(base(), "alp", Some(json!(0.5))),
            "alp",
            "0 < alp < 0.5",
        );
        assert_err(edit(base(), "alp", Some(json!(0))), "alp", "0 < alp < 0.5");
    }

    #[test]
    fn known_sigma_needs_positive_finite_sigma() {
        assert_err(edit(base(), "cost.sigma", None), "cost.sigma", "required");
        assert_err(
            edit(base(), "cost.sigma", Some(json!([]))),
            "cost.sigma",
            "empty",
        );
        assert_err(
            edit(base(), "cost.sigma", Some(json!([0.0]))),
            "cost.sigma[0]",
            "> 0",
        );
        assert_err(
            edit(base(), "cost.sigma", Some(json!([1.0, -2.0]))),
            "cost.sigma[1]",
            "> 0",
        );
    }

    #[test]
    fn state_weights_need_weights() {
        let doc = edit(
            base(),
            "cost",
            Some(json!({ "residual_model": "state_weights" })),
        );
        assert_err(doc, "cost.observed_state_weights", "required");
        let doc = edit(
            base(),
            "cost",
            Some(json!({ "residual_model": "state_weights", "observed_state_weights": [] })),
        );
        assert_err(doc, "cost.observed_state_weights", "empty");
        let doc = edit(
            base(),
            "cost",
            Some(json!({ "residual_model": "state_weights", "observed_state_weights": [2.0] })),
        );
        load(&doc).unwrap();
    }

    #[test]
    fn unused_vectors_are_accepted() {
        let doc = edit(
            base(),
            "cost",
            Some(
                json!({ "residual_model": "none", "sigma": [1.0], "observed_state_weights": [1.0] }),
            ),
        );
        load(&doc).unwrap();
    }

    #[test]
    fn bounds_match_p_count_and_are_ordered() {
        assert_err(
            edit(base(), "bounds.lb", Some(json!([0, 0, 0]))),
            "bounds.lb",
            "p_count 4",
        );
        assert_err(
            edit(base(), "bounds.ub", Some(json!([1, 1, 1, 1, 1]))),
            "bounds.ub",
            "p_count 4",
        );
        assert_err(
            edit(base(), "bounds.lb.2", Some(json!(0.5))),
            "bounds.lb[2]",
            "greater than ub",
        );
    }

    #[test]
    fn run_flags() {
        assert_err(
            edit(base(), "opt_solver.run.log_scale", Some(json!(2))),
            "opt_solver.run.log_scale",
            "0 or 1",
        );
        assert_err(
            edit(base(), "opt_solver.run.verbose", Some(json!(-1))),
            "opt_solver.run.verbose",
            "0 or 1",
        );
        let doc = edit(
            edit(base(), "opt_solver.run.output", Some(json!(1))),
            "opt_solver.run.verbose",
            Some(json!(0)),
        );
        assert_err(doc, "opt_solver.run.output", "requires verbose 1");
        assert_err(
            edit(base(), "opt_solver.run.local_search", Some(json!(0))),
            "opt_solver.run.local_search",
            "must be 1",
        );
    }

    #[test]
    fn run_defaults() {
        let mut doc = base();
        for k in ["log_scale", "output", "verbose", "local_search"] {
            doc = edit(doc, &format!("opt_solver.run.{}", k), None);
        }
        doc = edit(doc, "opt_solver.run.stopping_criteria.maxtime", None);
        let conf = load(&doc).unwrap();
        let run = conf.opt_solver().run();
        assert_eq!(
            (
                *run.log_scale(),
                *run.output(),
                *run.verbose(),
                *run.local_search()
            ),
            (1, 0, 0, 1)
        );
        assert_eq!(*run.stopping_criteria().maxtime(), -1.0);
        assert_eq!(*run.stopping_criteria().vtr(), f64::MIN);
    }

    #[test]
    fn vtr_values() {
        let s = "opt_solver.run.stopping_criteria.vtr";
        let conf = load(&edit(base(), s, Some(json!(-5.0)))).unwrap();
        assert_eq!(*conf.opt_solver().run().stopping_criteria().vtr(), -5.0);
        // The literal for -DBL_MAX reads back bit for bit.
        let sc: StoppingCriteria = parse_str(
            "t",
            r#"{ "maxevaluation": 1, "vtr": -1.7976931348623157e308 }"#,
        )
        .unwrap();
        assert_eq!(sc.vtr().to_bits(), f64::MIN.to_bits());
        let e = parse_str::<StoppingCriteria>("t", r#"{ "maxevaluation": 1, "vtr": -1.8e308 }"#)
            .unwrap_err();
        assert!(e.to_string().contains("vtr"), "{}", e);
    }

    #[test]
    fn stopping_criteria_ranges() {
        let s = "opt_solver.run.stopping_criteria";
        assert_err(
            edit(base(), &format!("{}.maxevaluation", s), Some(json!(0))),
            &format!("{}.maxevaluation", s),
            "> 0",
        );
        assert_err(
            edit(base(), &format!("{}.maxtime", s), Some(json!(0))),
            &format!("{}.maxtime", s),
            "> 0 or -1",
        );
        load(&edit(base(), &format!("{}.maxtime", s), Some(json!(-1)))).unwrap();
    }

    #[test]
    fn method_name() {
        assert_err(
            edit(
                base(),
                "opt_solver.method.name",
                Some(json!("ScatterSearch")),
            ),
            "opt_solver.method.name",
            "unknown variant",
        );
        let conf = load(&edit(
            base(),
            "opt_solver.method.name",
            Some(json!("SaCeSS")),
        ))
        .unwrap();
        assert_eq!(*conf.opt_solver().method().name(), MethodName::SaCess);
    }

    #[test]
    fn combination_is_1_or_2() {
        let p = "opt_solver.method.global_options";
        assert_err(
            edit(base(), p, Some(json!({ "combination": 3 }))),
            &format!("{}.combination", p),
            "1 or 2",
        );
        load(&edit(
            base(),
            p,
            Some(json!({ "combination": 2, "dim_ref": 5 })),
        ))
        .unwrap();
    }

    #[test]
    fn local_solver_whitelist() {
        let l = "opt_solver.method.local_options";
        assert_err(
            edit(base(), &format!("{}.solver", l), Some(json!("misqp"))),
            &format!("{}.solver", l),
            "must be one of",
        );
        assert_err(
            edit(
                base(),
                &format!("{}.solver", l),
                Some(json!("nl2sol.dn2gb")),
            ),
            &format!("{}.solver", l),
            "Jacobian",
        );
        assert_err(
            edit(base(), &format!("{}.finish", l), Some(json!("x"))),
            &format!("{}.finish", l),
            "must be one of",
        );
        load(&edit(
            base(),
            &format!("{}.finish", l),
            Some(json!("nl2sol.dn2fb")),
        ))
        .unwrap();
    }

    #[test]
    fn local_option_ranges() {
        let l = "opt_solver.method.local_options";
        assert_err(
            edit(base(), &format!("{}.evalmax", l), Some(json!(0))),
            &format!("{}.evalmax", l),
            "> 0",
        );
        assert_err(
            edit(base(), &format!("{}.n1", l), Some(json!(-1))),
            &format!("{}.n1", l),
            ">= 0",
        );
        assert_err(
            edit(base(), &format!("{}.n2", l), Some(json!(0))),
            &format!("{}.n2", l),
            ">= 1",
        );
        assert_err(
            edit(base(), &format!("{}.balance", l), Some(json!(1.5))),
            &format!("{}.balance", l),
            "0 <= balance <= 1",
        );
        assert_err(
            edit(base(), &format!("{}.tol", l), Some(json!(4))),
            &format!("{}.tol", l),
            "1, 2 or 3",
        );
    }

    #[test]
    fn parallelization_is_optional_and_checked() {
        load(&edit(base(), "opt_solver.parallelization", None)).unwrap();
        let p = "opt_solver.parallelization";
        assert_err(
            edit(base(), &format!("{}.name", p), Some(json!("star"))),
            &format!("{}.name", p),
            "unknown variant",
        );
        assert_err(
            edit(base(), &format!("{}.evals_threshold", p), Some(json!(-1))),
            &format!("{}.evals_threshold", p),
            ">= 0",
        );
    }

    #[test]
    fn init_solutions_rules() {
        let p = "opt_solver.init_solutions";
        assert_err(edit(base(), p, Some(json!([]))), p, "at least one");
        assert_err(
            edit(base(), p, Some(json!([[0.4, 0.016, 0.016]]))),
            &format!("{}[0]", p),
            "p_count 4",
        );
        assert_err(
            edit(base(), p, Some(json!([[0.4, 0.016, 0.016, 2.0]]))),
            &format!("{}[0][3]", p),
            "outside",
        );
        // Inclusive bounds: alpha-pinene starts on ub.
        load(&edit(base(), p, Some(json!([[1.0, 0.04, 0.04, 1.0]])))).unwrap();
        let two = json!([[0.4, 0.016, 0.016, 0.4], [0.5, 0.02, 0.02, 0.5]]);
        load(&edit(base(), p, Some(two.clone()))).unwrap();
        assert_err(
            edit(edit(base(), p, Some(two)), "time_scaling", Some(json!(0.5))),
            p,
            "only one point",
        );
    }

    // Files.

    fn examples_dir() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example-files")
    }

    fn examples() -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(examples_dir())
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.path().join("ess_cuqdyn.json").exists())
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        v.sort();
        v
    }

    fn example(name: &str, file: &str) -> String {
        examples_dir()
            .join(name)
            .join(file)
            .to_string_lossy()
            .to_string()
    }

    #[test]
    fn every_example_loads() {
        let names = examples();
        assert_eq!(names.len(), 9, "{:?}", names);
        for name in &names {
            let conf = CuqdynConfigRs::from_files(&example(name, "ess_cuqdyn.json"), None)
                .unwrap_or_else(|e| panic!("{}", e));
            assert_eq!(conf.name(), name);
            assert_eq!(*conf.opt_solver().method().name(), MethodName::EssSeq);
            let expr = conf.ode_expr().expr();
            if expr.len() == 1 && CompiledModel::from_identifier(&expr[0]).is_some() {
                assert!(["nfkb", "lotka-volterra", "alpha-pinene"].contains(&expr[0].as_str()));
            } else {
                assert_eq!(expr.len(), *conf.ode_expr().y_count() as usize, "{}", name);
            }

            // The two files of an example only differ in the solver.
            let mut sacess = CuqdynConfigRs::from_files(&example(name, "sacess_cuqdyn.json"), None)
                .unwrap_or_else(|e| panic!("{}", e));
            assert_eq!(*sacess.opt_solver().method().name(), MethodName::SaCess);
            sacess.description = conf.description.clone();
            sacess.opt_solver = conf.opt_solver.clone();
            assert_eq!(sacess, conf, "{}", name);
        }
    }

    #[test]
    fn identifier_examples() {
        for (name, id) in [
            ("alpha-pinene", "alpha-pinene"),
            ("alpha-pinene-partobs", "alpha-pinene"),
            ("lotka-volterra", "lotka-volterra"),
            ("nfkb-partobs", "nfkb"),
        ] {
            let conf = CuqdynConfigRs::from_files(&example(name, "ess_cuqdyn.json"), None).unwrap();
            assert_eq!(conf.ode_expr().expr(), &vec![id.to_string()], "{}", name);
        }
    }

    /// Number tokens of a JSON text, outside strings, in order.
    fn number_tokens(text: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut chars = text.chars().peekable();
        let mut in_str = false;
        let mut cur = String::new();
        while let Some(c) = chars.next() {
            if in_str {
                if c == '\\' {
                    chars.next();
                } else if c == '"' {
                    in_str = false;
                }
                continue;
            }
            if c == '"' {
                in_str = true;
            } else if c.is_ascii_digit() || c == '-' || (!cur.is_empty() && "+.eE".contains(c)) {
                cur.push(c);
                continue;
            }
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        }
        if !cur.is_empty() {
            out.push(cur);
        }
        out
    }

    #[test]
    fn float_parity_on_every_number_token() {
        let mut files: Vec<String> = Vec::new();
        for name in examples() {
            files.push(example(&name, "ess_cuqdyn.json"));
            files.push(example(&name, "sacess_cuqdyn.json"));
        }
        let mut count = 0;
        for f in &files {
            let text = fs::read_to_string(f).unwrap();
            for tok in number_tokens(&text) {
                let json: f64 = serde_json::from_str(&tok).unwrap();
                let rust: f64 = tok.parse().unwrap();
                assert_eq!(json.to_bits(), rust.to_bits(), "{} in {}", tok, f);
                count += 1;
            }
        }
        assert!(count > 500, "only {} tokens", count);
    }

    #[test]
    fn nfkb_sigma_parses_exactly() {
        let tok = "0.00094846778027688871";
        let json: f64 = serde_json::from_str(tok).unwrap();
        assert_eq!(json.to_bits(), tok.parse::<f64>().unwrap().to_bits());
        let conf =
            CuqdynConfigRs::from_files(&example("nfkb-partobs", "ess_cuqdyn.json"), None).unwrap();
        assert_eq!(
            conf.cost().sigma().as_ref().unwrap()[0].to_bits(),
            tok.parse::<f64>().unwrap().to_bits()
        );
    }

    // The -s merge.

    fn write_tmp(name: &str, text: &str) -> String {
        let dir = std::env::temp_dir().join(format!("cuqdyn-rs-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let p = dir.join(name);
        fs::write(&p, text).unwrap();
        p.to_string_lossy().to_string()
    }

    fn solver_part(doc: &Value) -> Value {
        json!({ "name": "ignored", "description": "ignored",
                "bounds": doc["bounds"].clone(), "opt_solver": doc["opt_solver"].clone() })
    }

    #[test]
    fn solver_file_replaces_both_blocks() {
        let c = write_tmp("merge-c.json", BASE);
        let other = edit(
            edit(base(), "opt_solver.method.name", Some(json!("SaCeSS"))),
            "bounds.ub.0",
            Some(json!(2.0)),
        );
        let s = write_tmp("merge-s.json", &solver_part(&other).to_string());
        let merged = CuqdynConfigRs::from_files(&c, Some(&s)).unwrap();
        assert_eq!(merged.name(), "test");
        assert_eq!(*merged.opt_solver().method().name(), MethodName::SaCess);
        assert_eq!(merged.bounds().ub()[0], 2.0);

        // Same values in one file give the same config.
        let single = write_tmp(
            "merge-single.json",
            &edit(other, "name", Some(json!("test"))).to_string(),
        );
        assert_eq!(CuqdynConfigRs::from_files(&single, None).unwrap(), merged);
    }

    #[test]
    fn full_config_as_solver_file_is_rejected() {
        let c = write_tmp("full-c.json", BASE);
        let e = CuqdynConfigRs::from_files(&c, Some(&c)).unwrap_err();
        assert!(e.message.contains("unknown field"), "{}", e);
        assert_eq!(e.file, c);
    }

    #[test]
    fn merge_errors_name_both_files() {
        let c = write_tmp("both-c.json", BASE);
        let other = edit(
            base(),
            "bounds",
            Some(json!({ "lb": [0, 0], "ub": [1, 1] })),
        );
        let s = write_tmp("both-s.json", &solver_part(&other).to_string());
        let e = CuqdynConfigRs::from_files(&c, Some(&s)).unwrap_err();
        assert_eq!(e.file, format!("{} + {}", c, s));
        assert_eq!(e.path, "bounds.lb");
    }

    #[test]
    fn xml_files_are_refused_with_a_hint() {
        let c = write_tmp("old.xml", "\n  <?xml version=\"1.0\"?><cuqdyn-config/>");
        let e = CuqdynConfigRs::from_files(&c, None).unwrap_err();
        assert!(e.message.contains("config_xml2json.py"), "{}", e);
    }
}
