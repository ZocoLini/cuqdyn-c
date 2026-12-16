/**
 * @file localsolvers.c
 * @author David R. Penas
 * @brief File containing function interfaces to use N2SOL local solver with 
 * eSS.
 */


#include <float.h>
#include <limits.h>
#include <math.h>
#include <method_module/common_solver_operations.h>
#include <method_module/eSS/parallel_functions_cooperative_eSS.h>
#include <method_module/structure_paralleltestbed.h>
#include <output/output.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include "method_module/evaluationinterface.h"

// The nl2sol routines (src_nl2sol/*.f). No header declares them any more, and
// method_module/local_solvers.h does not fit: its prototypes do not match these definitions.
void divset_(int *alg, int *iv, int *liv, int *lv, double *v);
void dn2gb_(int *n, int *p, double *x, double *b, int *iv, int *liv, int *lv, double *v, int *ui, double *ur,
            void *data, int *nproc, void *(*fitnessfunction)(double *, void *));
#ifdef MPI
#include <mpi.h>
#endif
#ifdef SACESS_OPENMP
#include <omp.h>
#endif

/// Relative step of the finite differences. The residuals come from an ODE
/// integration, so it has to be well above its tolerances.
#define NL2SOL_RELATIVE_STEP 3.1623e-4

/// State of one nl2sol run. It goes through the Fortran code untouched, as its
/// DATAAMIGO argument, and reaches calcr_ and calcj_.
typedef struct {
    experiment_total *exp;
    void *(*fitnessfunction)(double *, void *);
    int use_jacobian;
    long maxevals;
    const double *bounds;
    /// Last point evaluated with success and its residuals.
    double *last_x;
    double *last_r;
    int has_last;
    /// Best point of the run, the one that is returned.
    double *best_x;
    double best_cost;
} nl2sol_run;

/// Residuals at x. Returns 0 if the model cannot be evaluated there.
static int nl2sol_residuals(nl2sol_run *run, double *x, int n, int p, double *r) {
    int i, valid;
    double cost = 0.0;
    output_function *res;

    run->exp->execution.inner_ls_evals++;
    res = (output_function *) run->fitnessfunction(x, (void *) run->exp);

    valid = res->size_r == n && isfinite(res->value) && res->value < DBL_MAX;
    for (i = 0; valid && i < n; i++) {
        r[i] = res->R[i];
        cost += r[i] * r[i];
        valid = isfinite(r[i]);
    }
    deallocateoutputfunction_(res, run->exp);

    if (valid && cost < run->best_cost) {
        run->best_cost = cost;
        memcpy(run->best_x, x, p * sizeof(double));
    }
    return valid;
}

static int nl2sol_no_evaluations_left(const nl2sol_run *run) {
    return run->exp->execution.inner_ls_evals >= run->maxevals;
}

/// Forward differences, with a step relative to the size of each parameter. Inside the
/// bounds: if there is no room above, the step goes down. Returns 0 if a point
/// cannot be evaluated or there are no evaluations left.
static int nl2sol_finite_differences(nl2sol_run *run, const double *x, int n, int p, double *dr) {
    int i, k, valid = 1;
    double *point = (double *) malloc(p * sizeof(double));
    const double *r = run->last_r;

    memcpy(point, x, p * sizeof(double));
    for (k = 0; valid && k < p; k++) {
        double *column = dr + (size_t) k * n;
        const double lower = run->bounds[2 * k];
        const double upper = run->bounds[2 * k + 1];
        const double size = fabs(x[k]);
        // A zero does not say how big the parameter is, so it is taken from the bounds
        const int zero = size <= DBL_EPSILON * (upper - lower);
        double step = NL2SOL_RELATIVE_STEP * (zero ? 1e-3 * (upper - lower) : size);

        if (upper <= lower) {
            for (i = 0; i < n; i++) column[i] = 0.0;
            continue;
        }
        if (x[k] + step > upper) {
            // The side with more room, if the whole step fits in none
            if (x[k] - step >= lower) step = -step;
            else step = upper - x[k] >= x[k] - lower ? upper - x[k] : lower - x[k];
        }

        point[k] = x[k] + step;
        step = point[k] - x[k];
        valid = !nl2sol_no_evaluations_left(run) && nl2sol_residuals(run, point, n, p, column);
        if (!valid && !nl2sol_no_evaluations_left(run)) {
            // Try the other side before giving up
            point[k] = x[k] - step;
            if (point[k] >= lower && point[k] <= upper) {
                step = point[k] - x[k];
                valid = nl2sol_residuals(run, point, n, p, column);
            }
        }
        for (i = 0; valid && i < n; i++) column[i] = (column[i] - r[i]) / step;
        point[k] = x[k];
    }

    free(point);
    return valid;
}

/**
  * @brief this method calls to fortran subroutine to run the local method nl2sol, with bounds (dn2gb).
  * The Jacobian of the residuals is the one of experiment_total.jacobian or, without it, finite differences.
  * @param double x0 is the initial point, replaced by the best one found
  * @param gradient 1 to use experiment_total.jacobian if there is one, 0 for finite differences
  * @param nevals is the number of evaluations spent in the local solver
  * @param exp1 experiment_total struct, the main struct of program.
  * @param maxevals limit of evaluations, the ones of the finite differences included
  * @param iter limit of iterations
  * @param NPROC is the number of parallel processors
  * benchmark.
*/
void NL2SOL_pe(double *x0, int gradient, long *nevals, void *exp1, long maxevals, long iter, int *NPROC,  void *(*fitnessfunction)(double*, void*)) {
    int i, liv, lv, n, p, one = 1;
    int ui[2] = {0, 0};
    double ur[2] = {0.0, 0.0};
    int *IV;
    double *B, *X, *V;
    experiment_total *exp = (experiment_total *) exp1;
    output_function *res;
    nl2sol_run run;

    exp->execution.inner_ls_evals = 0;
    p = exp->test.bench.dim;

    run.exp = exp;
    run.fitnessfunction = fitnessfunction;
    run.use_jacobian = gradient && exp->jacobian != NULL;
    run.maxevals = maxevals;
    run.has_last = 0;
    run.best_cost = DBL_MAX;
    run.last_x = (double *) malloc(p * sizeof(double));
    run.best_x = (double *) malloc(p * sizeof(double));
    memcpy(run.best_x, x0, p * sizeof(double));

    // Only to know the number of residuals
    exp->execution.inner_ls_evals++;
    res = (output_function *) fitnessfunction(x0, (void *) exp);
    n = res->size_r;
    deallocateoutputfunction_(res, exp1);

    if (n > 0) {
        run.last_r = (double *) malloc(n * sizeof(double));

        // Minimum sizes given in dn2gb.f
        liv = 4 * p + 82;
        lv = 105 + p * (n + 2 * p + 21) + 2 * n;
        IV = (int *) calloc(liv, sizeof(int));
        V = (double *) calloc(lv, sizeof(double));
        X = (double *) malloc(p * sizeof(double));
        B = (double *) malloc(2 * p * sizeof(double));
        run.bounds = B;

        divset_(&one, IV, &liv, &lv, V);

        IV[13] = IV[14] = 0; //no covar

        IV[16] = maxevals > INT_MAX ? INT_MAX : (int) maxevals; //limit on fevals
        IV[17] = (int) iter; //max iter

        // C IV[18..23] are Fortran IV(19..24): OUTLEV, PARPRT, PRUNIT, SOLPRT,
        // STATPR and X0PRT. 0 turns each report off.
        for (i = 18; i <= 23; i++) IV[i] = 0;

        //The circadian problem fails if you don't specify this
        V[33] = 1e-9f;

        for (i = 0; i < p; ++i) {
            B[2 * i] = exp->test.bench.min_dom[i];
            B[2 * i + 1] = exp->test.bench.max_dom[i];
            X[i] = fmin(fmax(x0[i], B[2 * i]), B[2 * i + 1]);
        }

        dn2gb_(&n, &p, X, B, IV, &liv, &lv, V, ui, ur, &run, NPROC, fitnessfunction);

        // Not X: if the run stops for the evaluations, X is the last point tried
        memcpy(x0, run.best_x, p * sizeof(double));

        free(run.last_r);
        free(B);
        free(X);
        free(IV);
        free(V);
    }

    *nevals = *nevals + exp->execution.inner_ls_evals;

    free(run.last_x);
    free(run.best_x);
}


/**
 * @brief this method configures all the parameters to call nl2sol local solver
 * @param exp experiment_total struct, the main struct of program.
 * @param opt 1 to use the Jacobian of experiment_total if there is one, 0 for finite differences.
 * @return void function pointer of evaluation function of the selected
 * benchmark.
*/
void callnl2sol_(void * exp1_, void *(*fitnessfunction)(double*, void*),
         double *x0, long *neval, long *maxevals, long *iter, int *NPROC, int *opt) {
    NL2SOL_pe(x0, *opt, neval, exp1_, *maxevals, *iter, NPROC, fitnessfunction);
}


/// Residuals for dn2gb. nf = 0 tells it that x is not valid, and it tries a shorter step.
int calcr_(int *n, int *p, double *x, int *nf, double *r__, int *lty, double *ty, void* data, int *stop, int *NPROC, void *(*fitnessfunction)(double*, void*)) {
    nl2sol_run *run = (nl2sol_run *) data;

    if (nl2sol_no_evaluations_left(run)) {
        *stop = 1;
        return 1;
    }
    if (!nl2sol_residuals(run, x, *n, *p, r__)) {
        *nf = 0;
        return 1;
    }
    memcpy(run->last_x, x, *p * sizeof(double));
    memcpy(run->last_r, r__, *n * sizeof(double));
    run->has_last = 1;
    return 1;
}


/// Jacobian for dn2gb, n x p by columns. nf = 0 if it cannot be calculated at x.
int calcj_(int *n, int* p, double *x, int *nf, double *dr__, 
	int *lty, double *ty, void* data, int *stop, int *NPROC, void *(*fitnessfunction)(double*, void*)) {
    nl2sol_run *run = (nl2sol_run *) data;

    if (nl2sol_no_evaluations_left(run)) {
        *stop = 1;
        return 1;
    }

    if (run->use_jacobian) {
        run->exp->execution.inner_ls_evals++;
        if (run->exp->jacobian(x, run->exp, dr__) == 0) {
            return 1;
        }
        // It failed at this point: finite differences instead
    }

    // dn2gb can go back to the point before the last one
    if (!run->has_last || memcmp(run->last_x, x, *p * sizeof(double)) != 0) {
        if (nl2sol_no_evaluations_left(run)) {
            *stop = 1;
            return 1;
        }
        if (!nl2sol_residuals(run, x, *n, *p, run->last_r)) {
            run->has_last = 0;
            *nf = 0;
            return 1;
        }
        memcpy(run->last_x, x, *p * sizeof(double));
        run->has_last = 1;
    }
    if (!nl2sol_finite_differences(run, x, *n, *p, dr__)) {
        if (nl2sol_no_evaluations_left(run)) *stop = 1;
        else *nf = 0;
    }
    return 1;
}



void initlocalsolvervarsess_(void* exp1_){
    experiment_total *exp1;
    local_solver *local_s;

    exp1 = (experiment_total *) exp1_;    
    local_s = exp1->ls;
    local_s->counter = 0;
    local_s->total_local = 0.0;
    local_s->sucess_local = 0.0;
    local_s->state_ls = 0;
    local_s->sucess_interval = 0;
    local_s->num_ls = 0;
}


void addlocalscounteress_(void* exp1_){
    experiment_total *exp1;
    local_solver *local_s;

    exp1 = (experiment_total *) exp1_;    
    local_s = exp1->ls;
    local_s->counter++;
}


void setentervalueess_( void *exp1_, double *fval){
    experiment_total *exp1;
    local_solver *local_s;

    exp1 = (experiment_total *) exp1_;    
    local_s = exp1->ls;
    
    (*local_s).enter_value = *fval;
}
