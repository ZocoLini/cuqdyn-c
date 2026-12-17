/**
 * @file input_module.c
 * @author David R. Penas
 * @brief Fills experiment_total from the settings cuqdyn has already read and
 * validated (see input/sacess_conf.h).
 */

#include <input/input_module.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static int fail(const experiment_total *exptotal, const char *reason)
{
    if (exptotal->execution.idp == 0)
    {
        fprintf(stderr, "ERROR: sacess: invalid configuration: %s\n", reason);
    }
    return 0;
}

static char *copy_string(const char *s)
{
    char *copy = malloc(strlen(s) + 1);
    if (copy != NULL)
    {
        strcpy(copy, s);
    }
    return copy;
}

static double *copy_doubles(const double *values, int n)
{
    double *copy = malloc(n * sizeof(double));
    if (copy != NULL)
    {
        memcpy(copy, values, n * sizeof(double));
    }
    return copy;
}

int load_configuration(const SacessConf *conf, experiment_total *exptotal)
{
    experiment_testbed *test = &exptotal->test;
    int k;

    if (conf == NULL)
    {
        return fail(exptotal, "no configuration was given");
    }
    if (conf->dim <= 0 || conf->lb == NULL || conf->ub == NULL || conf->n_init_solutions < 1 ||
        conf->init_solutions == NULL || (conf->local_search && conf->solver == NULL))
    {
        return fail(exptotal, "internal error: incomplete problem settings");
    }

    // The method has to be one this build can run. execute_Solver would fall
    // back to the sequential eSS without a word otherwise.
#ifdef MPI
    if (conf->method != SACESS_METHOD_SACESS)
    {
        return fail(exptotal,
                    "opt_solver.method.global_search.solver: an MPI build needs \"SaCeSS\" here, and its opt_solver.parallelization block");
    }
    if (!conf->has_parallelization)
    {
        return fail(exptotal, "opt_solver.parallelization: SaCeSS needs it");
    }
#else
    if (conf->method != SACESS_METHOD_ESS_SEQ)
    {
        return fail(exptotal, "opt_solver.method.global_search.solver: SaCeSS needs an MPI build; this build runs eSS_seq only");
    }
#endif

    // run
    test->bench.type = copy_string("customized");
    test->bench.current_bench = 0;
    test->_log = conf->log_scale;
    test->output = conf->output;
    test->verbose = conf->verbose;
    test->local_search = conf->local_search;
    test->max_eval = conf->maxevaluation;
    test->maxtime = conf->maxtime;
    test->VTR = conf->vtr;
    test->namexml = "";
    test->init_repetition = 0;

    // Not used anywhere, but destroyexp frees it.
    {
        const char *slash = strchr(test->output_graph, '/');
        exptotal->execution.nameMatlab = copy_string(slash != NULL ? slash + 1 : "");
    }

    // method. The -1 sentinels leave the Fortran defaults in place
    // (ssm_default): the merge only copies values >= 0.
    experiment_method_ScatterSearch *method = calloc(1, sizeof(*method));
    user_options *uoptions = calloc(1, sizeof(*uoptions));
    global_options *goptions = calloc(1, sizeof(*goptions));
    local_options *loptions = calloc(1, sizeof(*loptions));
    if (method == NULL || uoptions == NULL || goptions == NULL || loptions == NULL)
    {
        free(method);
        free(uoptions);
        free(goptions);
        free(loptions);
        return fail(exptotal, "out of memory");
    }
    method->uoptions = uoptions;
    method->goptions = goptions;
    method->loptions = loptions;
    method->eSSversion = (char *) (conf->method == SACESS_METHOD_SACESS ? "saCeSS" : "ScatterSearch");
    exptotal->methodScatterSearch = method;
    exptotal->methodDE = NULL;

    uoptions->weight = -1;
    uoptions->tolc = -1.0;
    uoptions->prob_bound = conf->prob_bound;
    uoptions->nstuck_solution = conf->nstuck_solution;
    uoptions->strategy = -1;
    uoptions->inter_save = -1;

    goptions->dim_ref = conf->dim_ref;
    goptions->ndiverse = conf->ndiverse;
    goptions->initiate = -1;
    goptions->combination = conf->combination;
    goptions->regenerate = -1;
    // Never NULL, and never freed by destroyexp.
    goptions->delete1 = (char *) "";
    goptions->intens = -1;
    goptions->tolf = -1.0;
    goptions->diverse_criteria = -1;
    goptions->tolx = -1.0;
    goptions->n_stuck = conf->n_stuck;

    loptions->tol = conf->tol;
    loptions->iterprint = conf->iterprint;
    loptions->n1 = conf->n1;
    loptions->n2 = conf->n2;
    loptions->balance = conf->balance;
    loptions->evalmax = conf->evalmax;
    // Never NULL: solversinterface.c compares it whether or not there is a local search.
    loptions->solver = copy_string(conf->solver != NULL ? conf->solver : "none");
    loptions->finish = conf->finish != NULL ? copy_string(conf->finish) : NULL;
    loptions->bestx = conf->bestx;
    loptions->merit_filter = -1;
    loptions->distance_filter = -1;
    loptions->thfactor = -1.0;
    loptions->maxdistfactor = -1.0;
    loptions->wait_maxdist_limit = -1;
    loptions->wait_th_limit = -1;

    // parallelization: only an MPI build runs the parallel solvers.
#ifdef MPI
    parallelization_strategy *par = calloc(1, sizeof(*par));
    if (par == NULL)
    {
        return fail(exptotal, "out of memory");
    }
    par->type = conf->par_type == SACESS_PAR_ISLAND ? "island" : "cooperative";
    par->reception_threshold = conf->reception_threshold;
    par->evals_threshold = conf->evals_threshold;
    par->mult_num_sendSol = conf->mult_num_sendSol;
    par->minimum_num_sendSol = conf->minimum_num_sendSol;
    par->max_time_ite = conf->migration_max_time;
    par->NPROC = exptotal->execution.NPROC;
    exptotal->par_st = par;
#else
    exptotal->par_st = NULL;
#endif

    // problem. cuqdyn-c scales the bounds and the initial points
    // in place, so it gets its own copies.
    test->int_var = 0;
    test->bin_var = 0;
    test->ineq = 0;
    test->neq = 0;
    test->bench.dim = conf->dim;
    test->bench.CL = NULL;
    test->bench.CU = NULL;
    test->bench.min_dom = copy_doubles(conf->lb, conf->dim);
    test->bench.max_dom = copy_doubles(conf->ub, conf->dim);

    test->bench.number_init_sol = conf->n_init_solutions;
    test->bench.X0 = calloc(conf->n_init_solutions, sizeof(double *));
    test->bench.F0 = malloc(conf->n_init_solutions * sizeof(double));
    if (test->bench.min_dom == NULL || test->bench.max_dom == NULL || test->bench.X0 == NULL ||
        test->bench.F0 == NULL)
    {
        return fail(exptotal, "out of memory");
    }
    for (k = 0; k < conf->n_init_solutions; k++)
    {
        test->bench.X0[k] = copy_doubles(conf->init_solutions + (size_t) k * conf->dim, conf->dim);
        if (test->bench.X0[k] == NULL)
        {
            return fail(exptotal, "out of memory");
        }
        test->bench.F0[k] = DBL_MAX;
    }

    return 1;
}
