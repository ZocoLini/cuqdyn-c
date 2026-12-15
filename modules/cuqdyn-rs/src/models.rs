use crate::config::{CuqdynConfigRs, Invalid};
use fee::{prelude::*, EmptyResolver, IVRpn, IndexedResolver};
use std::env;

pub trait Model {
    fn eval(&mut self, t: f64, y: &[f64], ydot: &mut [f64], p: &[f64]);
}

type ModelContext = Context<
    Unlocked,
    IndexedResolver<Unlocked, f64>,
    EmptyResolver<Unlocked>,
    IndexedResolver<Locked, f64>,
    EmptyResolver<Locked>,
>;

struct GenericModel<'e> {
    exprs: Vec<Expr<IVRpn<'e>>>,
    ctx: ModelContext,
    stack: Vec<f64>,
}

/// The largest index fee can read: it keeps the number of a name in one byte,
/// so p256 would be p0.
const MAX_INDEX: usize = u8::MAX as usize;

/// Refuses what fee accepts but then gets wrong without any error: names other
/// than p0, p1... and y0, y1... (it takes a bare "p" as p0), brackets without
/// their pair, and a sign right after ^ ("y0 ^ -1" loses the order of the
/// operations).
fn check_expr(expr: &str, p_count: usize, y_count: usize) -> Result<(), String> {
    let bytes = expr.as_bytes();
    let mut brackets: Vec<u8> = Vec::new();
    let mut i = 0;

    while i < bytes.len() {
        let c = bytes[i];
        let start = i;
        i += 1;

        match c {
            b'(' | b'[' => brackets.push(c),
            b')' | b']' => {
                let open = if c == b')' { b'(' } else { b'[' };
                if brackets.pop() != Some(open) {
                    return Err(format!(
                        "{:?} without its {:?}",
                        char::from(c),
                        char::from(open)
                    ));
                }
            }
            b'^' => {
                // ^^ is the exclusive or, which has the same problem.
                if bytes.get(i) == Some(&b'^') {
                    i += 1;
                }
                let next = bytes[i..].iter().find(|b| !b.is_ascii_whitespace());
                if matches!(next, Some(b'-') | Some(b'!')) {
                    return Err("a signed exponent needs parentheses, as in y0 ^ (-1)".to_string());
                }
            }
            b'0'..=b'9' | b'.' => {
                while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
                    i += 1;
                }
                let number = &expr[start..i];
                if number.parse::<f64>().is_err() {
                    return Err(format!("{:?} is not a number", number));
                }
                if matches!(bytes.get(i), Some(b'e') | Some(b'E')) {
                    return Err(format!(
                        "{:?}: numbers with an exponent are not supported, write all the digits",
                        &expr[start..=i]
                    ));
                }
            }
            b'a'..=b'z' | b'A'..=b'Z' | b'_' => {
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                let name = &expr[start..i];
                if matches!(bytes.get(i), Some(b'(') | Some(b'[')) {
                    return Err(format!(
                        "{:?}: functions are not supported in the equations",
                        name
                    ));
                }
                if name != "true" && name != "false" {
                    check_name(name, p_count, y_count)?;
                }
            }
            _ => {}
        }
    }

    match brackets.pop() {
        Some(open) => Err(format!("{:?} is never closed", char::from(open))),
        None => Ok(()),
    }
}

fn check_name(name: &str, p_count: usize, y_count: usize) -> Result<(), String> {
    let count = match name.as_bytes()[0] {
        b'p' => p_count,
        b'y' => y_count,
        _ => 0,
    };
    let digits = &name[1..];
    // Digits only, and no p01: parse alone would take "+1" and leading zeros.
    let index = match digits.parse::<usize>() {
        Ok(n) if n.to_string() == digits => Some(n),
        _ => None,
    };

    match index {
        Some(n) if n < count && n <= MAX_INDEX => Ok(()),
        Some(n) if n < count => Err(format!(
            "{:?}: the equations can only use indices up to {}; write the model in models.rs",
            name, MAX_INDEX
        )),
        _ => Err(format!(
            "unknown variable {:?}, only p0 to p{} and y0 to y{} exist",
            name,
            p_count.saturating_sub(1),
            y_count.saturating_sub(1)
        )),
    }
}

impl<'e> GenericModel<'e> {
    /// Compiles every equation and evaluates it once, so a typo is reported
    /// while the configuration is loaded instead of aborting the process later.
    fn new(cuqdyn_conf: &'e CuqdynConfigRs) -> Result<Self, Invalid> {
        let mut var_resolver = fee::IndexedResolver::new();

        let p_count = *cuqdyn_conf.ode_expr().p_count();
        let y_count = *cuqdyn_conf.ode_expr().y_count();

        var_resolver.add_id('p', p_count as usize);
        var_resolver.add_id('y', y_count as usize);

        for i in 0..p_count {
            var_resolver.set('p', i as usize, 0.0);
        }

        for i in 0..y_count {
            var_resolver.set('y', i as usize, 0.0);
        }

        let fn_resolver = fee::EmptyResolver::new();

        let ctx = Context::new(var_resolver, fn_resolver);

        let mut exprs = Vec::new();

        for (i, s) in cuqdyn_conf.ode_expr().expr().iter().enumerate() {
            let invalid = |message: String| Invalid {
                path: format!("ode_expr.expr[{}]", i),
                message: format!("{:?}: {}", s, message),
            };

            check_expr(s, p_count as usize, y_count as usize).map_err(invalid)?;

            let expr = Expr::compile(s, &ctx).map_err(|e| invalid(e.to_string()))?;

            // The value does not matter (at 0 it may well not be finite). What
            // compile lets through, such as "p0 *", fails here.
            expr.eval(&ctx, &mut Vec::new())
                .map_err(|_| invalid("missing operand or operator".to_string()))?;

            exprs.push(expr);
        }

        Ok(Self {
            exprs,
            ctx,
            stack: Vec::with_capacity(2),
        })
    }
}

impl Model for GenericModel<'_> {
    fn eval(&mut self, _t: f64, y: &[f64], ydot: &mut [f64], p: &[f64]) {
        for (i, value) in y.iter().enumerate() {
            self.ctx.vars_mut().set('y', i, *value);
        }

        for (i, value) in p.iter().enumerate() {
            self.ctx.vars_mut().set('p', i, *value);
        }

        for (i, expr) in self.exprs.iter().enumerate() {
            ydot[i] = expr
                .eval(&self.ctx, &mut self.stack)
                .unwrap_or_else(|_| panic!("Error evaluating model expression with index {}", i));

            if !ydot[i].is_finite() {
                let def = env::var("CUQDYN_DEF_YDOT")
                    .unwrap_or_else(|_| "0.0".to_string())
                    .parse()
                    .unwrap_or(0.0);

                eprintln!(
                    "Expression {} evaluated to {} with params {:?}, setting to default value {}",
                    i + 1,
                    ydot[i],
                    p,
                    def
                );

                ydot[i] = def;
            }
        }
    }
}

struct LotkaVolterra;

impl Model for LotkaVolterra {
    fn eval(&mut self, _t: f64, y: &[f64], ydot: &mut [f64], p: &[f64]) {
        ydot[0] = y[0] * (p[0] - p[1] * y[1]);
        ydot[1] = y[1] * (p[2] * y[0] - p[3]);
    }
}

struct AlphaPinene;

impl Model for AlphaPinene {
    fn eval(&mut self, _t: f64, y: &[f64], ydot: &mut [f64], p: &[f64]) {
        let x1 = y[0];
        let _x2 = y[1];
        let x3 = y[2];
        let _x4 = y[3];
        let x5 = y[4];

        let p1 = p[0];
        let p2 = p[1];
        let p3 = p[2];
        let p4 = p[3];
        let p5 = p[4];

        ydot[0] = -(p1 + p2) * x1;
        ydot[1] = p1 * x1;
        ydot[2] = p2 * x1 - (p3 + p4) * x3 + p5 * x5;
        ydot[3] = p3 * x3;
        ydot[4] = p4 * x3 - p5 * x5;
    }
}

struct Nfkb;

impl Model for Nfkb {
    fn eval(&mut self, _t: f64, y: &[f64], ydot: &mut [f64], p: &[f64]) {
        ydot[0] = p[19] - p[20] * y[0] - p[16] * y[0];
        ydot[1] =
            p[16] * y[0] - p[18] * y[1] - p[17] * y[1] * y[7] - p[20] * y[1] - p[1] * y[1] * y[9]
                + p[2] * y[3]
                - p[3] * y[1] * y[12]
                + p[4] * y[4];
        ydot[2] = p[18] * y[1] + p[17] * y[1] * y[7] - p[20] * y[2];
        ydot[3] = p[1] * y[1] * y[9] - p[2] * y[3];
        ydot[4] = p[3] * y[1] * y[12] - p[4] * y[4];
        ydot[5] = p[10] * y[12] - p[0] * y[5] * y[9] + p[4] * y[4] - p[22] * y[5];
        ydot[6] = p[22] * p[21] * y[5] - p[0] * y[10] * y[6];
        ydot[7] = p[14] * y[8] - p[15] * y[7];
        ydot[8] = p[12] + p[11] * y[6] - p[13] * y[8];
        ydot[9] =
            -p[1] * y[1] * y[9] - p[0] * y[9] * y[5] + p[8] * y[11] - p[9] * y[9] - p[24] * y[9]
                + p[25] * y[10];
        ydot[10] = -p[0] * y[10] * y[6] + p[24] * p[21] * y[9] - p[25] * p[21] * y[10];
        ydot[11] = p[6] + p[5] * y[6] - p[7] * y[11];
        ydot[12] = p[0] * y[9] * y[5] - p[10] * y[12] - p[3] * y[1] * y[12] + p[23] * y[13];
        ydot[13] = p[0] * y[10] * y[6] - p[23] * p[21] * y[13];
        ydot[14] = p[27] + p[26] * y[6] - p[28] * y[14];
    }
}

/// The hard-coded models, selected by putting their identifier in
/// `ode_expr.expr` instead of the equations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompiledModel {
    Nfkb,
    LotkaVolterra,
    AlphaPinene,
}

impl CompiledModel {
    pub fn from_identifier(name: &str) -> Option<Self> {
        match name {
            "nfkb" => Some(Self::Nfkb),
            "lotka-volterra" => Some(Self::LotkaVolterra),
            "alpha-pinene" | "α-pinene" => Some(Self::AlphaPinene),
            _ => None,
        }
    }

    /// (y_count, p_count) the model is written for. The validator checks the
    /// configuration against it, since the compiled models index y and p
    /// directly.
    pub fn dims(self) -> (i32, i32) {
        match self {
            Self::Nfkb => (15, 29),
            Self::LotkaVolterra => (2, 4),
            Self::AlphaPinene => (5, 5),
        }
    }

    fn build(self) -> Box<dyn Model> {
        match self {
            Self::Nfkb => Box::new(Nfkb),
            Self::LotkaVolterra => Box::new(LotkaVolterra),
            Self::AlphaPinene => Box::new(AlphaPinene),
        }
    }
}

/// Builds the model a configuration describes: a compiled model when its
/// identifier is the only string in `ode_expr.expr`, the generic expression
/// evaluator otherwise.
pub fn build_model<'e>(cuqdyn_conf: &'e CuqdynConfigRs) -> Result<Box<dyn Model + 'e>, Invalid> {
    let expr = cuqdyn_conf.ode_expr().expr();
    if expr.len() == 1 {
        if let Some(model) = CompiledModel::from_identifier(&expr[0]) {
            return Ok(model.build());
        }
    }
    Ok(Box::new(GenericModel::new(cuqdyn_conf)?))
}
