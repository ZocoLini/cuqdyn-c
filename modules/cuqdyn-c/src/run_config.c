#include "run_config.h"

#include <input/sacess_conf.h>
#include <method_module/solversinterface.h>
#include <stdio.h>

int cuqdyn_check_run_config(const CuqdynConf *conf, const struct SacessConf *sacess, const CuqdynData *data, char *msg,
                            size_t msg_len)
{
    if (conf == NULL || sacess == NULL || data == NULL)
    {
        snprintf(msg, msg_len, "no configuration or no data to check");
        return 1;
    }

    if (data->n_states != conf->ode_expr.y_count)
    {
        snprintf(msg, msg_len, "problem.ode_expr: %d state(s), but the data file has %ld state columns",
                 conf->ode_expr.y_count, data->n_states);
        return 1;
    }

    if (data->m < 2)
    {
        snprintf(msg, msg_len,
                 "the data file has %ld row(s); it needs the initial condition and at least one more time point",
                 data->m);
        return 1;
    }

    switch (conf->cost.residual_model)
    {
        case RESIDUAL_MODEL_KNOWN_SIGMA:
            if (conf->cost.sigma_len != data->n_obs)
            {
                snprintf(msg, msg_len,
                         "cuqdyn-c_options.cost.sigma: %d value(s), but the data observes %d state(s); known_sigma "
                         "needs one per "
                         "observed state",
                         conf->cost.sigma_len, data->n_obs);
                return 1;
            }
            break;
        case RESIDUAL_MODEL_STATE_WEIGHTS:
            if (conf->cost.weights_len != data->n_obs)
            {
                snprintf(
                        msg, msg_len,
                        "cuqdyn-c_options.cost.observed_state_weights: %d value(s), but the data observes %d state(s); "
                        "state_weights needs one per observed state",
                        conf->cost.weights_len, data->n_obs);
                return 1;
            }
            break;
        default:
            break;
    }

        // The same rule as sacess's load_configuration, checked before any work.
#ifdef MPI
    if (sacess->method != SACESS_METHOD_SACESS)
    {
        snprintf(msg, msg_len,
                 "opt_solver.method.global_search.solver: an MPI build runs SaCeSS; use the example's "
                 "sacess_cuqdyn.json");
        return 1;
    }
    if (!sacess->has_parallelization)
    {
        snprintf(msg, msg_len, "opt_solver.parallelization: SaCeSS needs it");
        return 1;
    }
#else
    if (sacess->method != SACESS_METHOD_ESS_SEQ)
    {
        snprintf(msg, msg_len,
                 "opt_solver.method.global_search.solver: SaCeSS needs an MPI build; this build runs eSS_seq only");
        return 1;
    }
#endif

    return 0;
}

int cuqdyn_print_config_warnings(const struct SacessConf *sacess, FILE *out)
{
    int n = 0;

    if (sacess->method == SACESS_METHOD_ESS_SEQ && sacess->has_parallelization)
    {
        fprintf(out,
                "WARNING: eSS_seq is a sequential solver: the settings in opt_solver.parallelization are not used\n");
        n++;
    }
    if (sacess->method == SACESS_METHOD_SACESS && sacess->dim_ref != -1)
    {
        fprintf(out, "WARNING: SaCeSS gives every process its own population size: "
                     "opt_solver.method.global_search.dim_pop is not used\n");
        n++;
    }

    return n;
}

long cuqdyn_fit_groups(const ParallelOptions *options, const long nproc, const long refits, char *msg,
                       const size_t msg_len)
{
    const long min_workers = SACESS_MIN_WORKERS;
    long fits = options->parallel_fits;
    const long workers = options->sacess_workers;

    if (fits == 0 && workers == 0)
    {
        return refits < nproc ? refits : nproc;
    }

    if (fits > refits)
    {
        snprintf(msg, msg_len, "parallel_fits: %ld fits at a time, but there are only %ld refits", fits, refits);
        return 0;
    }

    if (workers != 0)
    {
        const long size = workers + 1;

        if (workers < min_workers)
        {
            snprintf(msg, msg_len, "sacess_workers: SaCeSS needs at least %ld workers, got %ld", min_workers, workers);
            return 0;
        }
        if (fits != 0 && fits * size != nproc)
        {
            snprintf(msg, msg_len,
                     "%ld parallel fit(s) with %ld workers + 1 coordinator each need %ld processes, but the run has "
                     "%ld. Use mpirun -np %ld",
                     fits, workers, fits * size, nproc, fits * size);
            return 0;
        }
        if (nproc % size != 0)
        {
            snprintf(msg, msg_len,
                     "sacess_workers: %ld workers + 1 coordinator are %ld processes for each SaCeSS, but the run has "
                     "%ld. Use mpirun -np %ld or a multiple of it",
                     workers, size, nproc, size);
            return 0;
        }

        fits = nproc / size;
        if (fits > refits)
        {
            snprintf(msg, msg_len,
                     "sacess_workers: %ld workers on %ld processes are %ld fits at a time, but there are only %ld "
                     "refits. Use mpirun -np %ld at most, or more workers",
                     workers, nproc, fits, refits, refits * size);
            return 0;
        }
        return fits;
    }

    if (nproc % fits != 0)
    {
        snprintf(msg, msg_len, "parallel_fits: %ld processes cannot be split into %ld equal groups. Use mpirun -np %ld",
                 nproc, fits, fits * (min_workers + 1));
        return 0;
    }

    const long size = nproc / fits;
    if (size > 1 && size <= min_workers)
    {
        snprintf(msg, msg_len,
                 "parallel_fits: %ld fit(s) on %ld processes leave %ld worker(s) + 1 coordinator to each one, but SaCeSS "
                 "needs at least %ld workers. Use mpirun -np %ld",
                 fits, nproc, size - 1, min_workers, fits * (min_workers + 1));
        return 0;
    }

    return fits;
}

/// What a fit on this many processes runs.
static const char *describe_fit(const long processes, char *text, const size_t len)
{
    if (processes > SACESS_MIN_WORKERS)
    {
        snprintf(text, len, "SaCeSS (%ld workers + 1 coordinator)", processes - 1);
    }
    else if (processes > 1)
    {
        snprintf(text, len, "sequential eSS (1 process, %ld idle)", processes - 1);
    }
    else
    {
        snprintf(text, len, "sequential eSS (1 process)");
    }
    return text;
}

void cuqdyn_print_fit_groups(const long nproc, const long refits, const long groups, FILE *out)
{
    char text[96];
    const long smallest = nproc / groups;
    const long bigger_groups = nproc % groups;

    fprintf(out, "Full-data fit: %s\n", describe_fit(nproc, text, sizeof(text)));
    fprintf(out, "Leave-one-out refits: %ld, %ld at a time, ", refits, groups);
    if (bigger_groups != 0)
    {
        fprintf(out, "%ld with %s and ", bigger_groups, describe_fit(smallest + 1, text, sizeof(text)));
        fprintf(out, "%ld with %s\n", groups - bigger_groups, describe_fit(smallest, text, sizeof(text)));
    }
    else
    {
        fprintf(out, "each with %s\n", describe_fit(smallest, text, sizeof(text)));
    }
    if (smallest <= SACESS_MIN_WORKERS)
    {
        fprintf(out, "SaCeSS needs at least %d workers + 1 coordinator in each fit. Use --sacess-workers to get them.\n",
                SACESS_MIN_WORKERS);
    }
}
