#include "run_config.h"

#include <input/sacess_conf.h>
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
