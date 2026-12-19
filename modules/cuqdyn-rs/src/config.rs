//! Reads and checks the JSON configuration.
//!
//! It has three blocks: `problem`, `cuqdyn-c_options` and `opt_solver`. A second
//! file (`-s`) can replace `opt_solver`. Unknown keys and `null` are errors.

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
        // More than 64 bits is always out of range.
        if v.abs() >= 9.3e18 {
            return Err(E::custom(format!("{} is out of range", v)));
        }
        Ok(v as i128)
    }
}

fn integral<'de, D: Deserializer<'de>>(d: D) -> Result<i128, D::Error> {
    d.deserialize_any(IntegralVisitor)
}

/// A C `int`: `3e3` is 3000, and `2.5` is an error.
fn de_int<'de, D: Deserializer<'de>>(d: D) -> Result<c_int, D::Error> {
    let v = integral(d)?;
    c_int::try_from(v).map_err(|_| de::Error::custom(format!("{} does not fit in a C int", v)))
}

/// A C `long`, as `de_int`.
fn de_long<'de, D: Deserializer<'de>>(d: D) -> Result<c_long, D::Error> {
    let v = integral(d)?;
    c_long::try_from(v).map_err(|_| de::Error::custom(format!("{} does not fit in a C long", v)))
}

/// An integer that sacess stores in a double.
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

/// As `de_integral_f64`, for a key that may be left out.
fn de_opt_integral_f64<'de, D: Deserializer<'de>>(d: D) -> Result<Option<f64>, D::Error> {
    de_integral_f64(d).map(Some)
}

/// A number or the string "auto".
struct AutoIntVisitor;

impl de::Visitor<'_> for AutoIntVisitor {
    type Value = Option<i128>;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("an integral number or \"auto\"")
    }

    fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
        IntegralVisitor.visit_i64(v).map(Some)
    }

    fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
        IntegralVisitor.visit_u64(v).map(Some)
    }

    fn visit_f64<E: de::Error>(self, v: f64) -> Result<Self::Value, E> {
        IntegralVisitor.visit_f64(v).map(Some)
    }

    fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
        match v {
            "auto" => Ok(None),
            _ => Err(E::invalid_value(de::Unexpected::Str(v), &self)),
        }
    }
}

/// A C `int` as `de_int`, or "auto", read as None.
fn auto_int<'de, D: Deserializer<'de>>(d: D) -> Result<Option<c_int>, D::Error> {
    d.deserialize_any(AutoIntVisitor)?
        .map(|v| {
            c_int::try_from(v)
                .map_err(|_| de::Error::custom(format!("{} does not fit in a C int", v)))
        })
        .transpose()
}

struct AutoF64Visitor;

impl de::Visitor<'_> for AutoF64Visitor {
    type Value = Option<f64>;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a number or \"auto\"")
    }

    fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
        Ok(Some(v as f64))
    }

    fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
        Ok(Some(v as f64))
    }

    fn visit_f64<E: de::Error>(self, v: f64) -> Result<Self::Value, E> {
        Ok(Some(v))
    }

    fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
        match v {
            "auto" => Ok(None),
            _ => Err(E::invalid_value(de::Unexpected::Str(v), &self)),
        }
    }
}

/// A double, or "auto", read as None.
fn auto_f64<'de, D: Deserializer<'de>>(d: D) -> Result<Option<f64>, D::Error> {
    d.deserialize_any(AutoF64Visitor)
}

/// An optional key: it can be missing, but not `null`.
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

/// Residual error model, as cuqdyn_weight_residuals.m. C declares it as an int.
#[repr(i32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResidualModel {
    #[default]
    None = 0,
    KnownSigma = 1,
    StateWeights = 2,
}

/// Initial condition of the cost. Predictions always start from the first data row.
#[repr(i32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EstimationInitialCondition {
    #[default]
    Data = 0,
    Y0 = 1,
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

/// Bounds of the parameters, one value each.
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
}

#[derive(Debug, Getters, Deserialize, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Run {
    /// 1: the random solutions are generated in logarithm. 0: in normal scale.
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
    pub(crate) stopping_criteria: StoppingCriteria,
}

#[derive(Debug, Getters, Deserialize, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct StoppingCriteria {
    /// Evaluations of the eSS. Only with eSS_seq.
    #[get = "pub"]
    #[serde(default, deserialize_with = "de_opt_integral_f64")]
    pub(crate) maxevaluation: Option<f64>,
    /// Evaluations of each SaCeSS worker. Only with SaCeSS.
    #[get = "pub"]
    #[serde(default, deserialize_with = "de_opt_integral_f64")]
    pub(crate) maxeval_worker: Option<f64>,
    /// Seconds; -1 lets sacess use its own limit.
    #[get = "pub"]
    #[serde(default = "minus_one_f64")]
    pub(crate) maxtime: f64,
    /// Stops when the cost reaches this value. Without it, never.
    #[get = "pub"]
    #[serde(default = "no_vtr")]
    pub(crate) vtr: f64,
}

impl StoppingCriteria {
    /// The evaluations sacess gets: the eSS total or each worker's.
    pub fn budget(&self) -> f64 {
        self.maxevaluation.or(self.maxeval_worker).unwrap_or(0.0)
    }
}

/// The optimiser. Whether this build can run it is checked in C.
#[repr(i32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum GlobalSolver {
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
    pub(crate) global_search: GlobalSearch,
    /// The local solver. Without this block there is no local search.
    #[get = "pub"]
    #[serde(default, deserialize_with = "not_null")]
    pub(crate) local_options: Option<LocalOptions>,
}

/// The scatter search. Without a key, or with "auto", it is the sacess default.
#[derive(Debug, Getters, Deserialize, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct GlobalSearch {
    #[get = "pub"]
    pub(crate) solver: GlobalSolver,
    /// Size of the population. Not used by SaCeSS: every process has its own.
    #[get = "pub"]
    #[serde(default, deserialize_with = "auto_int")]
    pub(crate) dim_pop: Option<c_int>,
    #[get = "pub"]
    #[serde(default, deserialize_with = "auto_int")]
    pub(crate) ndiverse: Option<c_int>,
    #[get = "pub"]
    #[serde(default, deserialize_with = "auto_int")]
    pub(crate) combination: Option<c_int>,
    #[get = "pub"]
    #[serde(default, deserialize_with = "auto_int")]
    pub(crate) n_stuck: Option<c_int>,
    #[get = "pub"]
    #[serde(default, deserialize_with = "auto_int")]
    pub(crate) nstuck_solution: Option<c_int>,
    #[get = "pub"]
    #[serde(default, deserialize_with = "auto_f64")]
    pub(crate) prob_bound: Option<f64>,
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ParallelizationName {
    #[default]
    #[serde(alias = "auto")]
    Cooperative = 0,
    Island = 1,
}

/// Settings of SaCeSS. "auto" takes the `AUTO_*` constants below.
#[derive(Debug, Getters, Deserialize, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Parallelization {
    #[get = "pub"]
    #[serde(default)]
    pub(crate) name: ParallelizationName,
    /// Leave-one-out refits running at the same time.
    #[get = "pub"]
    #[serde(default, deserialize_with = "auto_int")]
    pub(crate) parallel_fits: Option<c_int>,
    /// Workers of the SaCeSS run of each of those refits, without its coordinator.
    #[get = "pub"]
    #[serde(default, deserialize_with = "auto_int")]
    pub(crate) sacess_workers: Option<c_int>,
    #[get = "pub"]
    #[serde(default, deserialize_with = "auto_int")]
    pub(crate) reception_threshold: Option<c_int>,
    #[get = "pub"]
    #[serde(default, deserialize_with = "auto_int")]
    pub(crate) evals_threshold: Option<c_int>,
    #[get = "pub"]
    #[serde(rename = "mult_num_sendSol", default, deserialize_with = "auto_int")]
    pub(crate) mult_num_send_sol: Option<c_int>,
    #[get = "pub"]
    #[serde(rename = "minimum_num_sendSol", default, deserialize_with = "auto_int")]
    pub(crate) minimum_num_send_sol: Option<c_int>,
    #[get = "pub"]
    #[serde(default, deserialize_with = "auto_f64")]
    pub(crate) migration_max_time: Option<f64>,
}

pub const AUTO_RECEPTION_THRESHOLD: c_int = 1;
pub const AUTO_EVALS_THRESHOLD: c_int = 1;
pub const AUTO_MULT_NUM_SEND_SOL: c_int = 10;
pub const AUTO_MINIMUM_NUM_SEND_SOL: c_int = 20;
pub const AUTO_MIGRATION_MAX_TIME: f64 = 10.0;

// --- The whole file --------------------------------------------------------------

/// The model and what is known about it before any fit.
#[derive(Debug, Getters, Deserialize, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Problem {
    /// Example name, used in messages.
    #[get = "pub"]
    #[serde(default)]
    pub(crate) name: String,
    /// Free text; read and ignored.
    #[get = "pub"]
    #[serde(default)]
    pub(crate) description: String,
    /// One equation per state, or the name of a compiled model.
    #[get = "pub"]
    #[serde(deserialize_with = "de_trimmed_strings")]
    pub(crate) ode_expr: Vec<String>,
    #[get = "pub"]
    pub(crate) cvodes_tolerances: Tolerances,
    #[get = "pub"]
    pub(crate) bounds: Bounds,
    /// Starting points. Only the first one is warm started and time scaled.
    #[get = "pub"]
    pub(crate) init_solutions: Vec<Vec<f64>>,
    #[get = "pub"]
    #[serde(default, deserialize_with = "not_null")]
    pub(crate) y0: Option<Vec<f64>>,
}

/// The UQ settings.
#[derive(Debug, Getters, Deserialize, Clone, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct CuqdynOptions {
    #[get = "pub"]
    pub(crate) alp: f64,
    #[get = "pub"]
    pub(crate) cost: CostOptions,
    #[get = "pub"]
    pub(crate) fim: FimOptions,
    #[get = "pub"]
    pub(crate) time_scaling: f64,
    #[get = "pub"]
    pub(crate) estimation_initial_condition: EstimationInitialCondition,
}

impl Default for CuqdynOptions {
    fn default() -> Self {
        Self {
            alp: default_alp(),
            cost: CostOptions::default(),
            fim: FimOptions::default(),
            time_scaling: default_time_scaling(),
            estimation_initial_condition: EstimationInitialCondition::default(),
        }
    }
}

#[derive(Debug, Getters, Deserialize, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CuqdynConfigRs {
    #[get = "pub"]
    pub(crate) problem: Problem,
    #[get = "pub"]
    #[serde(rename = "cuqdyn-c_options", default)]
    pub(crate) options: CuqdynOptions,
    #[get = "pub"]
    pub(crate) opt_solver: OptSolver,
}

/// The `-s` file: its `opt_solver` replaces the one of the main file.
#[derive(Debug, Deserialize, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SolverFile {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub opt_solver: OptSolver,
}

// --- Parsing ---------------------------------------------------------------------

/// dn2gb uses the Jacobian of the model, and dn2fb finite differences.
const LOCAL_SOLVERS: [&str; 3] = ["dhc", "nl2sol.dn2gb", "nl2sol.dn2fb"];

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

/// Parses one JSON document. The errors name the key.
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
    /// The compiled model `ode_expr` names, if any.
    fn compiled(&self) -> Option<CompiledModel> {
        self.problem
            .ode_expr
            .iter()
            .find_map(|e| CompiledModel::from_identifier(e))
    }

    /// Number of states: that of the compiled model, or one per equation.
    pub fn y_count(&self) -> i32 {
        match self.compiled() {
            Some(model) => model.dims().0,
            None => self.problem.ode_expr.len() as i32,
        }
    }

    /// Number of parameters: the bounds have one value for each.
    pub fn p_count(&self) -> i32 {
        self.problem.bounds.lb.len() as i32
    }

    /// Reads `config` and the optional `solver_override`, and checks the result.
    pub fn from_files(config: &str, solver_override: Option<&str>) -> Result<Self, ConfigError> {
        let mut conf: Self = parse_str(config, &read_file(config)?)?;
        let mut source = config.to_string();
        if let Some(solver) = solver_override {
            let s: SolverFile = parse_str(solver, &read_file(solver)?)?;
            conf.opt_solver = s.opt_solver;
            source = format!("{} + {}", config, solver);
        }
        conf.validate()
            .map_err(|e| ConfigError::new(source, e.path, e.message))?;
        Ok(conf)
    }

    /// The checks that do not need the data. The rest are done in C.
    pub fn validate(&self) -> Result<(), Invalid> {
        self.validate_model()?;
        self.validate_bounds()?;
        self.validate_options()?;
        self.validate_opt_solver()?;
        // Last, as it is the costliest check and needs sane counts.
        models::build_model(self)?;
        Ok(())
    }

    fn validate_model(&self) -> Result<(), Invalid> {
        let pr = &self.problem;
        check_string("problem.name", &pr.name)?;
        check_string("problem.description", &pr.description)?;
        if pr.ode_expr.is_empty() {
            return invalid("problem.ode_expr", "must not be empty");
        }
        for (i, e) in pr.ode_expr.iter().enumerate() {
            let path = format!("problem.ode_expr[{}]", i);
            if e.is_empty() {
                return invalid(path, "empty expression");
            }
            check_string(&path, e)?;
            if pr.ode_expr.len() != 1 && CompiledModel::from_identifier(e).is_some() {
                return invalid(
                    path,
                    format!(
                        "{:?} is a compiled-model identifier and must be the only string",
                        e
                    ),
                );
            }
        }
        let n = self.y_count() as usize;
        for (path, len) in [
            (
                "problem.cvodes_tolerances.atol",
                pr.cvodes_tolerances.atol.len(),
            ),
            ("problem.y0", pr.y0.as_ref().map_or(n, |y0| y0.len())),
        ] {
            if len != n {
                return invalid(
                    path,
                    format!("{} value(s), but the model has {} state(s)", len, n),
                );
            }
        }
        Ok(())
    }

    fn validate_options(&self) -> Result<(), Invalid> {
        let o = &self.options;
        if o.alp <= 0.0 || o.alp >= 0.5 {
            return invalid(
                "cuqdyn-c_options.alp",
                format!("must satisfy 0 < alp < 0.5, got {}", o.alp),
            );
        }
        if o.time_scaling <= 0.0 {
            return invalid(
                "cuqdyn-c_options.time_scaling",
                format!("must be > 0, got {}", o.time_scaling),
            );
        }
        if o.estimation_initial_condition == EstimationInitialCondition::Y0
            && self.problem.y0.is_none()
        {
            return invalid(
                "cuqdyn-c_options.estimation_initial_condition",
                "\"y0\" needs problem.y0",
            );
        }
        let c = &o.cost;
        match c.residual_model {
            ResidualModel::KnownSigma => match &c.sigma {
                None => {
                    return invalid(
                        "cuqdyn-c_options.cost.sigma",
                        "required by residual_model known_sigma",
                    )
                }
                Some(s) if s.is_empty() => {
                    return invalid("cuqdyn-c_options.cost.sigma", "must not be empty")
                }
                Some(s) => {
                    for (i, v) in s.iter().enumerate() {
                        if !v.is_finite() || *v <= 0.0 {
                            return invalid(
                                format!("cuqdyn-c_options.cost.sigma[{}]", i),
                                format!("must be finite and > 0, got {}", v),
                            );
                        }
                    }
                }
            },
            ResidualModel::StateWeights => match &c.observed_state_weights {
                None => {
                    return invalid(
                        "cuqdyn-c_options.cost.observed_state_weights",
                        "required by residual_model state_weights",
                    )
                }
                Some(w) if w.is_empty() => {
                    return invalid(
                        "cuqdyn-c_options.cost.observed_state_weights",
                        "must not be empty",
                    )
                }
                Some(w) => {
                    for (i, v) in w.iter().enumerate() {
                        if !v.is_finite() {
                            return invalid(
                                format!("cuqdyn-c_options.cost.observed_state_weights[{}]", i),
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
        let pr = &self.problem;
        let b = &pr.bounds;
        let p = b.lb.len();
        if p == 0 {
            return invalid("problem.bounds.lb", "must not be empty");
        }
        if b.ub.len() != p {
            return invalid(
                "problem.bounds.ub",
                format!("{} value(s), but lb has {}", b.ub.len(), p),
            );
        }
        if let Some(model) = self.compiled() {
            let n = model.dims().1 as usize;
            if p != n {
                return invalid(
                    "problem.bounds",
                    format!(
                        "{} parameter(s), but the compiled model {:?} has {}",
                        p, pr.ode_expr[0], n
                    ),
                );
            }
        }
        for i in 0..p {
            if b.lb[i] > b.ub[i] {
                return invalid(
                    format!("problem.bounds.lb[{}]", i),
                    format!("{} is greater than ub {}", b.lb[i], b.ub[i]),
                );
            }
        }

        let path = "problem.init_solutions";
        let pts = &pr.init_solutions;
        if pts.is_empty() {
            return invalid(path, "needs at least one point");
        }
        if pts.len() > 1 && self.options.time_scaling != 1.0 {
            return invalid(
                path,
                "only one point is allowed when time_scaling is not 1, since only the first \
                 one is scaled",
            );
        }
        for (k, x) in pts.iter().enumerate() {
            if x.len() != p {
                return invalid(
                    format!("{}[{}]", path, k),
                    format!(
                        "{} value(s), but the bounds have {} parameter(s)",
                        x.len(),
                        p
                    ),
                );
            }
            for (i, v) in x.iter().enumerate() {
                if *v < b.lb[i] || *v > b.ub[i] {
                    return invalid(
                        format!("{}[{}][{}]", path, k, i),
                        format!("{} is outside the bounds [{}, {}]", v, b.lb[i], b.ub[i]),
                    );
                }
            }
        }
        Ok(())
    }

    fn validate_global_search(&self) -> Result<(), Invalid> {
        let g = "opt_solver.method.global_search";
        let gs = &self.opt_solver.method.global_search;
        // The combination step divides by dim_pop - 2.
        for (key, v, min) in [
            ("dim_pop", gs.dim_pop, 3),
            ("ndiverse", gs.ndiverse, 1),
            ("n_stuck", gs.n_stuck, 0),
            ("nstuck_solution", gs.nstuck_solution, 0),
        ] {
            if let Some(v) = v.filter(|v| *v < min) {
                return invalid(
                    format!("{}.{}", g, key),
                    format!("must be >= {} or \"auto\", got {}", min, v),
                );
            }
        }
        if let Some(c) = gs.combination.filter(|c| *c != 1 && *c != 2) {
            return invalid(
                format!("{}.combination", g),
                format!("must be 1, 2 or \"auto\", got {}", c),
            );
        }
        if let Some(v) = gs.prob_bound.filter(|v| !(0.0..=1.0).contains(v)) {
            return invalid(
                format!("{}.prob_bound", g),
                format!("must be between 0 and 1 or \"auto\", got {}", v),
            );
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
        let sc = &run.stopping_criteria;
        let s = "opt_solver.run.stopping_criteria";
        // eSS_seq has one budget, and each SaCeSS worker its own.
        let (key, budget) = match os.method.global_search.solver {
            GlobalSolver::EssSeq => {
                if sc.maxeval_worker.is_some() {
                    return invalid(
                        format!("{}.maxeval_worker", s),
                        "only for SaCeSS; eSS_seq takes maxevaluation",
                    );
                }
                ("maxevaluation", sc.maxevaluation)
            }
            GlobalSolver::SaCess => {
                if sc.maxevaluation.is_some() {
                    return invalid(
                        format!("{}.maxevaluation", s),
                        "SaCeSS takes maxeval_worker, the evaluations of each worker",
                    );
                }
                ("maxeval_worker", sc.maxeval_worker)
            }
        };
        match budget {
            None => return invalid(format!("{}.{}", s, key), format!("missing field `{}`", key)),
            Some(v) if v <= 0.0 => {
                return invalid(format!("{}.{}", s, key), format!("must be > 0, got {}", v))
            }
            Some(_) => {}
        }
        if sc.maxtime <= 0.0 && sc.maxtime != -1.0 {
            return invalid(
                format!("{}.maxtime", s),
                format!("must be > 0 or -1, got {}", sc.maxtime),
            );
        }

        self.validate_global_search()?;
        if let Some(lo) = &os.method.local_options {
            validate_local_options(lo)?;
        }

        if let Some(par) = &os.parallelization {
            let pp = "opt_solver.parallelization";
            for (key, v) in [
                ("parallel_fits", par.parallel_fits),
                ("sacess_workers", par.sacess_workers),
            ] {
                if let Some(v) = v.filter(|v| *v < 1) {
                    return invalid(
                        format!("{}.{}", pp, key),
                        format!("must be >= 1 or \"auto\", got {}", v),
                    );
                }
            }
            for (key, v) in [
                ("reception_threshold", par.reception_threshold),
                ("evals_threshold", par.evals_threshold),
                ("mult_num_sendSol", par.mult_num_send_sol),
                ("minimum_num_sendSol", par.minimum_num_send_sol),
            ] {
                if let Some(v) = v.filter(|v| *v < 0) {
                    return invalid(
                        format!("{}.{}", pp, key),
                        format!("must be >= 0, got {}", v),
                    );
                }
            }
            if let Some(t) = par.migration_max_time.filter(|t| *t < 0.0) {
                return invalid(
                    format!("{}.migration_max_time", pp),
                    format!("must be >= 0, got {}", t),
                );
            }
        }

        Ok(())
    }
}

fn validate_local_options(lo: &LocalOptions) -> Result<(), Invalid> {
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
    Ok(())
}

fn check_string(path: &str, s: &str) -> Result<(), Invalid> {
    if s.contains('\0') {
        return invalid(path, "contains a NUL byte");
    }
    Ok(())
}

fn check_local_solver(path: &str, solver: &str) -> Result<(), Invalid> {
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
    fn preset(
        rtol: f64,
        y_count: usize,
        p_count: usize,
        expr: &[&str],
        time_scaling: f64,
        y0: Option<Vec<f64>>,
    ) -> Self {
        Self {
            problem: Problem {
                name: String::new(),
                description: String::new(),
                ode_expr: expr.iter().map(|s| s.to_string()).collect(),
                cvodes_tolerances: Tolerances {
                    rtol,
                    atol: vec![1e-8; y_count],
                },
                bounds: Bounds {
                    lb: vec![0.0; p_count],
                    ub: vec![1.0; p_count],
                },
                init_solutions: vec![vec![0.5; p_count]],
                y0,
            },
            options: CuqdynOptions {
                time_scaling,
                ..CuqdynOptions::default()
            },
            opt_solver: Self::preset_solver(),
        }
    }

    /// Minimal valid optimiser settings.
    fn preset_solver() -> OptSolver {
        OptSolver {
            run: Run {
                log_scale: 1,
                output: 0,
                verbose: 0,
                stopping_criteria: StoppingCriteria {
                    maxevaluation: Some(1000.0),
                    maxeval_worker: None,
                    maxtime: -1.0,
                    vtr: f64::MIN,
                },
            },
            method: Method {
                global_search: GlobalSearch {
                    solver: GlobalSolver::EssSeq,
                    dim_pop: None,
                    ndiverse: None,
                    combination: None,
                    n_stuck: None,
                    nstuck_solution: None,
                    prob_bound: None,
                },
                local_options: Some(LocalOptions {
                    solver: "dhc".to_string(),
                    tol: 2,
                    evalmax: 100,
                    iterprint: 0,
                    n1: 1,
                    n2: 10,
                    balance: 0.25,
                    finish: None,
                    bestx: -1,
                }),
            },
            parallelization: None,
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
      "problem": {
        "name": "test",
        "ode_expr": ["(p0 - p1 * y1) * y0", "(p2 * y0 - p3) * y1"],
        "cvodes_tolerances": { "rtol": 1e-6, "atol": [1e-8, 1e-8] },
        "bounds": { "lb": [0.1, 0.004, 0.004, 0.1], "ub": [1.0, 0.04, 0.04, 1.0] },
        "init_solutions": [[0.4, 0.016, 0.016, 0.4]]
      },
      "cuqdyn-c_options": {
        "alp": 0.025,
        "cost": { "residual_model": "known_sigma", "sigma": [2.5], "sigma_is_known": true }
      },
      "opt_solver": {
        "run": { "log_scale": 1, "output": 0, "verbose": 1,
                 "stopping_criteria": { "maxevaluation": 2000, "maxtime": 1e10 } },
        "method": { "global_search": { "solver": "eSS_seq", "dim_pop": "auto" },
                    "local_options": { "solver": "dhc", "tol": 2, "evalmax": 400,
                                       "iterprint": 0, "n1": 1, "n2": 10, "balance": 0.25 } },
        "parallelization": { "name": "cooperative", "reception_threshold": 1,
                             "evals_threshold": 1000, "mult_num_sendSol": 10,
                             "minimum_num_sendSol": 20, "migration_max_time": 10 }
      }
    }"#;

    fn base() -> Value {
        serde_json::from_str(BASE).unwrap()
    }

    /// Sets `path` to `v`, or removes the key if `v` is None.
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

    /// base() with SaCeSS, so with the budget of each worker.
    fn sacess_base() -> Value {
        let sc = "opt_solver.run.stopping_criteria";
        let doc = edit(
            base(),
            "opt_solver.method.global_search.solver",
            Some(json!("SaCeSS")),
        );
        let doc = edit(doc, &format!("{}.maxevaluation", sc), None);
        edit(doc, &format!("{}.maxeval_worker", sc), Some(json!(2000)))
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
        assert_eq!(
            *conf
                .opt_solver
                .method
                .local_options
                .as_ref()
                .unwrap()
                .evalmax(),
            400
        );
        assert_eq!(
            *conf.opt_solver.run.stopping_criteria.maxevaluation(),
            Some(2000.0)
        );
    }

    // The XML tests, ported.

    #[test]
    fn enum_options_come_from_their_strings() {
        let doc = edit(
            base(),
            "cuqdyn-c_options.fim",
            Some(json!({ "parameterization": "natural" })),
        );
        let conf = load(&doc).unwrap();
        assert_eq!(
            *conf.options().cost().residual_model(),
            ResidualModel::KnownSigma
        );
        assert_eq!(
            *conf.options().fim().parameterization(),
            FimParameterization::Natural
        );
    }

    #[test]
    fn enum_options_default_when_absent() {
        let doc = edit(base(), "cuqdyn-c_options.cost", None);
        let conf = load(&doc).unwrap();
        assert_eq!(*conf.options().cost().residual_model(), ResidualModel::None);
        assert_eq!(
            *conf.options().fim().parameterization(),
            FimParameterization::Log
        );
        assert_eq!(*conf.options().alp(), 0.025);
        assert_eq!(*conf.options().time_scaling(), 1.0);
    }

    #[test]
    fn unknown_enum_option_is_an_error() {
        let e = err(edit(
            base(),
            "cuqdyn-c_options.fim",
            Some(json!({ "parameterization": "asd" })),
        ));
        assert_eq!(e.path, "cuqdyn-c_options.fim.parameterization");
        assert!(e.message.contains("asd"), "{}", e);
    }

    #[test]
    fn compiled_model_identifier_is_kept_alone() {
        let mut doc = base();
        doc["problem"]["ode_expr"] = json!([" alpha-pinene "]);
        doc["problem"]["cvodes_tolerances"]["atol"] = json!(vec![1e-8; 5]);
        doc["problem"]["bounds"] = json!({ "lb": vec![0; 5], "ub": vec![1; 5] });
        doc["problem"]["init_solutions"] = json!([vec![1; 5]]);
        let conf = load(&doc).unwrap();
        assert_eq!(conf.problem().ode_expr(), &vec!["alpha-pinene".to_string()]);
        assert_eq!((conf.y_count(), conf.p_count()), (5, 5));
    }

    #[test]
    fn nfkb_identifier_survives_trimming() {
        let conf = CuqdynConfigRs::nfkb();
        let mut doc: Value = serde_json::from_str(BASE).unwrap();
        doc = edit(doc, "problem.ode_expr", Some(json!([" nfkb "])));
        doc = edit(
            doc,
            "problem.cvodes_tolerances.atol",
            Some(json!(vec![1e-8; 15])),
        );
        doc = edit(
            doc,
            "problem.bounds",
            Some(json!({ "lb": vec![0.0; 29], "ub": vec![1.0; 29] })),
        );
        doc = edit(doc, "problem.init_solutions", Some(json!([vec![0.5; 29]])));
        doc = edit(doc, "cuqdyn-c_options.time_scaling", Some(json!(0.001)));
        doc = edit(
            doc,
            "problem.y0",
            Some(json!(conf.problem().y0().clone().unwrap())),
        );
        let loaded = load(&doc).unwrap();
        assert_eq!(loaded.problem().ode_expr(), conf.problem().ode_expr());
        assert_eq!(loaded.problem().y0(), conf.problem().y0());
        assert_eq!(*loaded.options().time_scaling(), 0.001);
    }

    #[test]
    fn logistic_equation_is_kept() {
        let doc = edit(
            edit(
                base(),
                "problem.ode_expr",
                Some(json!(["  p0 * y0 * (1 - y0 / p1)  "])),
            ),
            "problem.cvodes_tolerances.atol",
            Some(json!([1e-8])),
        );
        let doc = edit(
            doc,
            "problem.bounds",
            Some(json!({ "lb": [0, 0], "ub": [1, 200] })),
        );
        let doc = edit(doc, "problem.init_solutions", Some(json!([[0.5, 150]])));
        let conf = load(&doc).unwrap();
        assert_eq!(
            conf.problem().ode_expr(),
            &vec!["p0 * y0 * (1 - y0 / p1)".to_string()]
        );
    }

    // Parsing rules.

    #[test]
    fn unknown_keys_are_rejected_everywhere() {
        for path in [
            "extra",
            "problem.cvodes_tolerances.extra",
            "problem.extra",
            "cuqdyn-c_options.extra",
            "cuqdyn-c_options.cost.extra",
            "problem.bounds.extra",
            "opt_solver.extra",
            "opt_solver.run.extra",
            "opt_solver.run.stopping_criteria.extra",
            "opt_solver.method.extra",
            "opt_solver.method.global_search.extra",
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
        let e = err(edit(
            base(),
            "cuqdyn-c_options.fim",
            Some(json!({ "ridge": 1 })),
        ));
        assert!(e.message.contains("unknown field `ridge`"), "{}", e);
        // Keys of the first JSON format.
        for path in [
            "ode_expr",
            "tolerances",
            "bounds",
            "opt_solver.init_solutions",
            "opt_solver.run.local_search",
            "opt_solver.method.name",
            "opt_solver.method.global_options",
        ] {
            let e = err(edit(base(), path, Some(json!(1))));
            assert!(e.message.contains("unknown field"), "{}: {}", path, e);
        }
    }

    #[test]
    fn explicit_null_is_rejected() {
        for path in [
            "problem.y0",
            "cuqdyn-c_options",
            "cuqdyn-c_options.alp",
            "cuqdyn-c_options.cost",
            "cuqdyn-c_options.cost.sigma",
            "cuqdyn-c_options.fim",
            "opt_solver.parallelization",
            "opt_solver.parallelization.evals_threshold",
            "opt_solver.method.global_search.dim_pop",
            "opt_solver.method.local_options",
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
        for path in [
            "problem",
            "problem.ode_expr",
            "problem.cvodes_tolerances",
            "problem.bounds",
            "problem.init_solutions",
            "opt_solver",
            "opt_solver.run.stopping_criteria.maxevaluation",
            "opt_solver.method.global_search",
            "opt_solver.method.global_search.solver",
            "opt_solver.method.local_options.solver",
            "opt_solver.method.local_options.evalmax",
            "opt_solver.method.local_options.n1",
            "opt_solver.method.local_options.n2",
            "opt_solver.method.local_options.balance",
        ] {
            let key = path.rsplit('.').next().unwrap();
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
    fn auto_is_the_same_as_leaving_the_key_out() {
        let g = "opt_solver.method.global_search";
        let p = "opt_solver.parallelization";
        let mut auto = base();
        let mut absent = base();
        for path in [
            format!("{}.dim_pop", g),
            format!("{}.ndiverse", g),
            format!("{}.combination", g),
            format!("{}.n_stuck", g),
            format!("{}.nstuck_solution", g),
            format!("{}.prob_bound", g),
            format!("{}.name", p),
            format!("{}.parallel_fits", p),
            format!("{}.sacess_workers", p),
            format!("{}.reception_threshold", p),
            format!("{}.evals_threshold", p),
            format!("{}.mult_num_sendSol", p),
            format!("{}.minimum_num_sendSol", p),
            format!("{}.migration_max_time", p),
        ] {
            auto = edit(auto, &path, Some(json!("auto")));
            absent = edit(absent, &path, None);
            assert_err(edit(base(), &path, Some(json!("default"))), &path, "auto");
        }
        let conf = load(&auto).unwrap();
        assert_eq!(conf, load(&absent).unwrap());

        let (c, _storage) = crate::sacess_conf::build(&conf);
        assert_eq!((c.dim_ref, c.ndiverse, c.combination), (-1, -1, -1));
        assert_eq!((c.n_stuck, c.nstuck_solution, c.prob_bound), (-1, -1, -1.0));
        assert_eq!((c.has_parallelization, c.par_type), (1, 0));
        assert_eq!((c.reception_threshold, c.evals_threshold), (1, 1));
        assert_eq!((c.mult_num_send_sol, c.minimum_num_send_sol), (10, 20));
        assert_eq!(c.migration_max_time, 10.0);
    }

    #[test]
    fn process_split_is_optional_and_positive() {
        let p = "opt_solver.parallelization";
        let conf = load(&base()).unwrap();
        let par = conf.opt_solver.parallelization.unwrap();
        assert_eq!((par.parallel_fits, par.sacess_workers), (None, None));

        let doc = edit(base(), &format!("{}.parallel_fits", p), Some(json!(4)));
        let doc = edit(doc, &format!("{}.sacess_workers", p), Some(json!(3)));
        let par = load(&doc).unwrap().opt_solver.parallelization.unwrap();
        assert_eq!((par.parallel_fits, par.sacess_workers), (Some(4), Some(3)));

        for key in ["parallel_fits", "sacess_workers"] {
            let path = format!("{}.{}", p, key);
            assert_err(edit(base(), &path, Some(json!(0))), &path, ">= 1");
        }
    }

    #[test]
    fn written_values_reach_sacess() {
        let doc = edit(
            sacess_base(),
            "opt_solver.method.global_search",
            Some(
                json!({ "solver": "SaCeSS", "dim_pop": 8, "ndiverse": 50, "combination": 2,
                         "n_stuck": 3, "nstuck_solution": 4, "prob_bound": 0.5 }),
            ),
        );
        let (c, _storage) = crate::sacess_conf::build(&load(&doc).unwrap());
        assert_eq!((c.method, c.local_search, c.dim), (1, 1, 4));
        assert_eq!((c.dim_ref, c.ndiverse, c.combination), (8, 50, 2));
        assert_eq!((c.n_stuck, c.nstuck_solution, c.prob_bound), (3, 4, 0.5));
        assert_eq!(c.evals_threshold, 1000);
    }

    #[test]
    fn without_local_options_there_is_no_local_search() {
        let conf = load(&edit(base(), "opt_solver.method.local_options", None)).unwrap();
        let (c, _storage) = crate::sacess_conf::build(&conf);
        assert_eq!(c.local_search, 0);
        assert!(c.solver.is_null() && c.finish.is_null());
        assert_eq!((c.n1, c.n2, c.evalmax), (-1, -1, -1));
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
                .as_ref()
                .unwrap()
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
            Some(3000.0)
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
            edit(
                base(),
                "opt_solver.method.global_search.dim_pop",
                Some(json!(8.5)),
            ),
            "opt_solver.method.global_search.dim_pop",
            "integral",
        );
    }

    #[test]
    fn syntax_errors_carry_line_and_column() {
        let e =
            parse_str::<CuqdynConfigRs>("t.json", "{\n  \"problem\": {\n  oops\n}").unwrap_err();
        assert!(e.message.contains("line 3"), "{}", e);
        let e = parse_str::<CuqdynConfigRs>("t.json", &format!("{} {{}}", BASE)).unwrap_err();
        assert!(e.message.contains("trailing"), "{}", e);
    }

    // Validation rules, one test each.

    #[test]
    fn counts_come_from_the_equations_and_the_bounds() {
        let conf = load(&base()).unwrap();
        assert_eq!((conf.y_count(), conf.p_count()), (2, 4));
        let conf = CuqdynConfigRs::nfkb();
        assert_eq!((conf.y_count(), conf.p_count()), (15, 29));

        // A fifth parameter exists as soon as it has bounds.
        let mut doc = edit(
            base(),
            "problem.ode_expr",
            Some(json!(["p0 * y0", "p4 * y1"])),
        );
        assert_err(doc.clone(), "problem.ode_expr[1]", "only p0 to p3");
        doc["problem"]["bounds"] = json!({ "lb": vec![0; 5], "ub": vec![1; 5] });
        doc["problem"]["init_solutions"] = json!([vec![0.5; 5]]);
        load(&doc).unwrap();
    }

    #[test]
    fn equations_give_the_number_of_states() {
        assert_err(
            edit(base(), "problem.ode_expr", Some(json!(["p0 * y0"]))),
            "problem.cvodes_tolerances.atol",
            "2 value(s), but the model has 1 state(s)",
        );
        assert_err(
            edit(base(), "problem.ode_expr", Some(json!([]))),
            "problem.ode_expr",
            "empty",
        );
        assert_err(
            edit(base(), "problem.ode_expr", Some(json!(["p0 * y0", "  "]))),
            "problem.ode_expr[1]",
            "empty",
        );
    }

    #[test]
    fn identifier_must_be_alone_and_match_dims() {
        assert_err(
            edit(
                base(),
                "problem.ode_expr",
                Some(json!(["lotka-volterra", "p0"])),
            ),
            "problem.ode_expr[0]",
            "only string",
        );
        let doc = edit(base(), "problem.ode_expr", Some(json!(["nfkb"])));
        assert_err(doc.clone(), "problem.cvodes_tolerances.atol", "15 state(s)");
        let doc = edit(
            doc,
            "problem.cvodes_tolerances.atol",
            Some(json!(vec![1e-8; 15])),
        );
        assert_err(doc, "problem.bounds", "\"nfkb\" has 29");
    }

    #[test]
    fn equations_must_compile() {
        assert_err(
            edit(
                base(),
                "problem.ode_expr",
                Some(json!(["p0 * y0", "p0 * * y1"])),
            ),
            "problem.ode_expr[1]",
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
                edit(base(), "problem.ode_expr", Some(json!(["p0 * y0", expr]))),
                "problem.ode_expr[1]",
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
            let doc = edit(base(), "problem.ode_expr", Some(json!(["p0 * y0", expr])));
            if let Err(e) = load(&doc) {
                panic!("{}: {}", expr, e);
            }
        }
    }

    #[test]
    fn equation_indices_have_a_limit() {
        let mut doc = base();
        doc["problem"]["ode_expr"] = json!(["p255 * y0", "p256 * y1"]);
        doc["problem"]["bounds"] = json!({ "lb": vec![0.1; 300], "ub": vec![1.0; 300] });
        doc["problem"]["init_solutions"] = json!([vec![0.5; 300]]);
        assert_err(doc, "problem.ode_expr[1]", "indices up to 255");
    }

    #[test]
    fn nul_bytes_are_rejected() {
        assert_err(
            edit(
                base(),
                "problem.ode_expr",
                Some(json!(["p0 * y0", "p1\u{0}"])),
            ),
            "problem.ode_expr[1]",
            "NUL",
        );
    }

    #[test]
    fn estimation_from_y0_needs_y0() {
        let doc = edit(
            base(),
            "cuqdyn-c_options.estimation_initial_condition",
            Some(json!("y0")),
        );
        assert_err(
            doc.clone(),
            "cuqdyn-c_options.estimation_initial_condition",
            "needs problem.y0",
        );
        let doc = edit(doc, "problem.y0", Some(json!([1, 2])));
        let conf = load(&doc).unwrap();
        assert_eq!(
            *conf.options().estimation_initial_condition(),
            EstimationInitialCondition::Y0
        );
        assert_err(
            edit(
                base(),
                "cuqdyn-c_options.estimation_initial_condition",
                Some(json!("first_row")),
            ),
            "cuqdyn-c_options.estimation_initial_condition",
            "unknown variant",
        );
    }

    #[test]
    fn atol_and_y0_match_the_states() {
        assert_err(
            edit(
                base(),
                "problem.cvodes_tolerances.atol",
                Some(json!([1e-8])),
            ),
            "problem.cvodes_tolerances.atol",
            "2 state(s)",
        );
        assert_err(
            edit(base(), "problem.y0", Some(json!([1, 2, 3]))),
            "problem.y0",
            "2 state(s)",
        );
    }

    #[test]
    fn time_scaling_and_alp_ranges() {
        assert_err(
            edit(base(), "cuqdyn-c_options.time_scaling", Some(json!(0))),
            "cuqdyn-c_options.time_scaling",
            "> 0",
        );
        assert_err(
            edit(base(), "cuqdyn-c_options.alp", Some(json!(0.5))),
            "cuqdyn-c_options.alp",
            "0 < alp < 0.5",
        );
        assert_err(
            edit(base(), "cuqdyn-c_options.alp", Some(json!(0))),
            "cuqdyn-c_options.alp",
            "0 < alp < 0.5",
        );
    }

    #[test]
    fn known_sigma_needs_positive_finite_sigma() {
        assert_err(
            edit(base(), "cuqdyn-c_options.cost.sigma", None),
            "cuqdyn-c_options.cost.sigma",
            "required",
        );
        assert_err(
            edit(base(), "cuqdyn-c_options.cost.sigma", Some(json!([]))),
            "cuqdyn-c_options.cost.sigma",
            "empty",
        );
        assert_err(
            edit(base(), "cuqdyn-c_options.cost.sigma", Some(json!([0.0]))),
            "cuqdyn-c_options.cost.sigma[0]",
            "> 0",
        );
        assert_err(
            edit(
                base(),
                "cuqdyn-c_options.cost.sigma",
                Some(json!([1.0, -2.0])),
            ),
            "cuqdyn-c_options.cost.sigma[1]",
            "> 0",
        );
    }

    #[test]
    fn state_weights_need_weights() {
        let doc = edit(
            base(),
            "cuqdyn-c_options.cost",
            Some(json!({ "residual_model": "state_weights" })),
        );
        assert_err(
            doc,
            "cuqdyn-c_options.cost.observed_state_weights",
            "required",
        );
        let doc = edit(
            base(),
            "cuqdyn-c_options.cost",
            Some(json!({ "residual_model": "state_weights", "observed_state_weights": [] })),
        );
        assert_err(doc, "cuqdyn-c_options.cost.observed_state_weights", "empty");
        let doc = edit(
            base(),
            "cuqdyn-c_options.cost",
            Some(json!({ "residual_model": "state_weights", "observed_state_weights": [2.0] })),
        );
        load(&doc).unwrap();
    }

    #[test]
    fn unused_vectors_are_accepted() {
        let doc = edit(
            base(),
            "cuqdyn-c_options.cost",
            Some(
                json!({ "residual_model": "none", "sigma": [1.0], "observed_state_weights": [1.0] }),
            ),
        );
        load(&doc).unwrap();
    }

    #[test]
    fn bounds_agree_and_are_ordered() {
        assert_err(
            edit(base(), "problem.bounds.ub", Some(json!([1, 1, 1, 1, 1]))),
            "problem.bounds.ub",
            "5 value(s), but lb has 4",
        );
        assert_err(
            edit(
                base(),
                "problem.bounds",
                Some(json!({ "lb": [], "ub": [] })),
            ),
            "problem.bounds.lb",
            "empty",
        );
        assert_err(
            edit(base(), "problem.bounds.lb.2", Some(json!(0.5))),
            "problem.bounds.lb[2]",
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
    }

    #[test]
    fn run_defaults() {
        let mut doc = base();
        for k in ["log_scale", "output", "verbose"] {
            doc = edit(doc, &format!("opt_solver.run.{}", k), None);
        }
        doc = edit(doc, "opt_solver.run.stopping_criteria.maxtime", None);
        let conf = load(&doc).unwrap();
        let run = conf.opt_solver().run();
        assert_eq!((*run.log_scale(), *run.output(), *run.verbose()), (1, 0, 0));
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
    fn budget_key_follows_the_solver() {
        let sc = "opt_solver.run.stopping_criteria";
        let conf = load(&sacess_base()).unwrap();
        assert_eq!(conf.opt_solver().run().stopping_criteria().budget(), 2000.0);
        let (c, _storage) = crate::sacess_conf::build(&conf);
        assert_eq!(c.maxevaluation, 2000.0);
        assert_eq!(
            load(&base())
                .unwrap()
                .opt_solver()
                .run()
                .stopping_criteria()
                .budget(),
            2000.0
        );

        let both = edit(
            sacess_base(),
            &format!("{}.maxevaluation", sc),
            Some(json!(2000)),
        );
        assert_err(
            both,
            &format!("{}.maxevaluation", sc),
            "SaCeSS takes maxeval_worker",
        );
        let ess = edit(base(), &format!("{}.maxeval_worker", sc), Some(json!(2000)));
        assert_err(ess, &format!("{}.maxeval_worker", sc), "only for SaCeSS");
        let none = edit(sacess_base(), &format!("{}.maxeval_worker", sc), None);
        assert_err(
            none,
            &format!("{}.maxeval_worker", sc),
            "missing field `maxeval_worker`",
        );
        let zero = edit(
            sacess_base(),
            &format!("{}.maxeval_worker", sc),
            Some(json!(0)),
        );
        assert_err(zero, &format!("{}.maxeval_worker", sc), "> 0");
    }

    #[test]
    fn method_name() {
        assert_err(
            edit(
                base(),
                "opt_solver.method.global_search.solver",
                Some(json!("ScatterSearch")),
            ),
            "opt_solver.method.global_search.solver",
            "unknown variant",
        );
        let conf = load(&sacess_base()).unwrap();
        assert_eq!(
            *conf.opt_solver().method().global_search().solver(),
            GlobalSolver::SaCess
        );
    }

    #[test]
    fn global_search_ranges() {
        let g = "opt_solver.method.global_search";
        for (key, v, needle) in [
            ("dim_pop", json!(2), ">= 3"),
            ("dim_pop", json!(-1), "auto"),
            ("ndiverse", json!(0), ">= 1"),
            ("n_stuck", json!(-1), ">= 0"),
            ("nstuck_solution", json!(-1), ">= 0"),
            ("combination", json!(3), "1, 2 or"),
            ("prob_bound", json!(1.5), "between 0 and 1"),
        ] {
            let path = format!("{}.{}", g, key);
            assert_err(edit(base(), &path, Some(v)), &path, needle);
        }
    }

    #[test]
    fn local_solver_whitelist() {
        let l = "opt_solver.method.local_options";
        assert_err(
            edit(base(), &format!("{}.solver", l), Some(json!("misqp"))),
            &format!("{}.solver", l),
            "must be one of",
        );
        load(&edit(
            base(),
            &format!("{}.solver", l),
            Some(json!("nl2sol.dn2gb")),
        ))
        .unwrap();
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
        let p = "problem.init_solutions";
        assert_err(edit(base(), p, Some(json!([]))), p, "at least one");
        assert_err(
            edit(base(), p, Some(json!([[0.4, 0.016, 0.016]]))),
            &format!("{}[0]", p),
            "4 parameter(s)",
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
            edit(
                edit(base(), p, Some(two)),
                "cuqdyn-c_options.time_scaling",
                Some(json!(0.5)),
            ),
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
            assert_eq!(conf.problem().name(), name);
            assert_eq!(
                *conf.opt_solver().method().global_search().solver(),
                GlobalSolver::EssSeq
            );
            assert!(conf.opt_solver().parallelization().is_none(), "{}", name);

            // The two files of an example only differ in the solver.
            let mut sacess = CuqdynConfigRs::from_files(&example(name, "sacess_cuqdyn.json"), None)
                .unwrap_or_else(|e| panic!("{}", e));
            assert_eq!(
                *sacess.opt_solver().method().global_search().solver(),
                GlobalSolver::SaCess
            );
            assert!(sacess.opt_solver().parallelization().is_some(), "{}", name);
            sacess.problem.description = conf.problem.description.clone();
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
            assert_eq!(conf.problem().ode_expr(), &vec![id.to_string()], "{}", name);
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
            conf.options().cost().sigma().as_ref().unwrap()[0].to_bits(),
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
                "opt_solver": doc["opt_solver"].clone() })
    }

    #[test]
    fn solver_file_replaces_the_solver_only() {
        let c = write_tmp("merge-c.json", BASE);
        let other = sacess_base();
        let s = write_tmp("merge-s.json", &solver_part(&other).to_string());
        let merged = CuqdynConfigRs::from_files(&c, Some(&s)).unwrap();
        assert_eq!(merged.problem().name(), "test");
        assert_eq!(
            *merged.opt_solver().method().global_search().solver(),
            GlobalSolver::SaCess
        );

        // Same values in one file give the same config.
        let single = write_tmp("merge-single.json", &other.to_string());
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
        let other = edit(base(), "opt_solver.run.log_scale", Some(json!(2)));
        let s = write_tmp("both-s.json", &solver_part(&other).to_string());
        let e = CuqdynConfigRs::from_files(&c, Some(&s)).unwrap_err();
        assert_eq!(e.file, format!("{} + {}", c, s));
        assert_eq!(e.path, "opt_solver.run.log_scale");
    }

    #[test]
    fn xml_files_are_refused_with_a_hint() {
        let c = write_tmp("old.xml", "\n  <?xml version=\"1.0\"?><cuqdyn-config/>");
        let e = CuqdynConfigRs::from_files(&c, None).unwrap_err();
        assert!(e.message.contains("config_xml2json.py"), "{}", e);
    }
}
