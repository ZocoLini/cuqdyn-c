#ifndef CONFIG_H
#define CONFIG_H

#include <stddef.h>

/*
 * These structs mirror the #[repr(C)] definitions in cuqdyn-rs/src/context.rs
 * field for field: a change here needs the same change there.
 */

typedef struct
{
    double rtol;
    int atol_len;
    double *atol;

} Tolerances;

typedef struct
{
    int y_count;
    int p_count;
    char **exprs;
} OdeExpr;

typedef struct
{
    int len;
    double *array;
} Y0;

/// Residual error model, mirroring cuqdyn_weight_residuals.m.
typedef enum
{
    RESIDUAL_MODEL_NONE = 0,
    RESIDUAL_MODEL_KNOWN_SIGMA = 1,
    RESIDUAL_MODEL_STATE_WEIGHTS = 2,
} ResidualModel;

typedef struct
{
    int residual_model;
    int sigma_len;
    double *sigma;
    /// When set, residuals are already standardized and the FIM variance scale is 1.
    int sigma_is_known;
    double sigma_floor;
    int weights_len;
    double *weights;
} CostOptions;

/// Initial condition of the cost. Predictions always start from the first data row.
typedef enum
{
    ESTIMATION_IC_DATA = 0,
    ESTIMATION_IC_Y0 = 1,
} EstimationInitialCondition;

typedef struct
{
    /// 0 = natural parameters, 1 = log parameters.
    int parameterization;
    double relative_ridge;
    double rank_tol_factor;
    double weak_fraction_threshold;
} FimConfigOptions;

/// How an MPI run splits its processes over the leave-one-out refits. 0 = auto.
typedef struct
{
    /// Refits running at the same time.
    int parallel_fits;
    /// Workers of the SaCeSS run of each of those refits, without its coordinator.
    int sacess_workers;
} ParallelOptions;

typedef struct
{
    Tolerances tolerances;
    OdeExpr ode_expr;
    double time_scaling;
    Y0 y0;
    int estimation_initial_condition;
    /// Predictive region level; bands are nominally 1 - 2*alp.
    double alp;
    CostOptions cost;
    FimConfigOptions fim;
    ParallelOptions parallel;
} CuqdynConf;

typedef void *CuqDynContext;

struct SacessConf;

/* Functions of cuqdyn-rs (modules/cuqdyn-rs/src/lib.rs). */

/// Reads the configuration and the optional solver file (or NULL). Returns NULL on error.
CuqDynContext build_cuqdyn_context_from_file(const char *config, const char *solver_override);
void destroy_cuqdyn_context(CuqDynContext context);
CuqdynConf *get_cuqdyn_conf(CuqDynContext context);
/// Optimiser settings for sacess, borrowed from the context. NULL for a NULL context.
const struct SacessConf *get_sacess_conf(CuqDynContext context);
void eval_f_exprs(double t, double *y, double *ydot, double *params, CuqDynContext context);
/// Turns the debug messages of cuqdyn-rs on (non-zero) or off, the default.
void cuqdyn_rs_set_debug_log(int on);
/// Copy at most n field offsets into offsets and return the struct size.
size_t sacess_conf_layout(size_t *offsets, size_t n);
size_t cuqdyn_conf_layout(size_t *offsets, size_t n);

/// Builds the process-wide context; see build_cuqdyn_context_from_file.
CuqDynContext init_cuqdyn_context_from_file(const char *config, const char *solver_override);
CuqDynContext get_cuqdyn_context();

#endif // CONFIG_H
