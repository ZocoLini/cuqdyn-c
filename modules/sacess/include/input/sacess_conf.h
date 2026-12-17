#ifndef SACESS_CONF_H
#define SACESS_CONF_H

/*
 * Settings of the optimiser, read from the JSON file. SacessConfC in cuqdyn-rs
 * has the same fields: change both together. -1 is the sacess default.
 */

#define SACESS_METHOD_ESS_SEQ 0
#define SACESS_METHOD_SACESS 1

#define SACESS_PAR_COOPERATIVE 0
#define SACESS_PAR_ISLAND 1

typedef struct SacessConf
{
    /* run */
    int log_scale;
    int output;
    int verbose;
    int local_search; /* 0: no local solver, and solver is NULL */
    double maxevaluation;
    double maxtime; /* seconds, or -1 */
    double vtr;

    /* method */
    int method; /* SACESS_METHOD_* */
    double prob_bound;
    int nstuck_solution;
    int dim_ref;
    int ndiverse;
    int combination;
    int n_stuck;
    const char *solver; /* NULL without local search */
    const char *finish; /* NULL when absent */
    long evalmax;
    int tol;
    int iterprint;
    int n1;
    int n2;
    double balance;
    int bestx;

    /* parallelization, meaningful only when has_parallelization is set */
    int has_parallelization;
    int par_type; /* SACESS_PAR_* */
    int reception_threshold;
    int evals_threshold;
    int mult_num_sendSol;
    int minimum_num_sendSol;
    double migration_max_time;

    /* problem */
    int dim;
    const double *lb;
    const double *ub;
    int n_init_solutions;
    const double *init_solutions; /* n_init_solutions x dim, row-major */
} SacessConf;

#endif // SACESS_CONF_H
