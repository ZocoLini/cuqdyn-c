#ifndef RUN_CONFIG_H
#define RUN_CONFIG_H

#include <stddef.h>
#include <stdio.h>

#include "config.h"
#include "data_reader.h"

/*
 * Checks the configuration against the data it is about to run on, before any
 * fit starts:
 *  - known_sigma: cost.sigma has exactly one value per observed state;
 *  - state_weights: cost.observed_state_weights has exactly one per observed state
 *    (both as cuqdyn_weight_residuals.m);
 *  - the data file has one state column per state of problem.ode_expr;
 *  - the data file has at least two rows, so there is something to leave out;
 *  - this build can run the method in opt_solver (eSS_seq in serial, SaCeSS with
 *    a parallelization block under MPI).
 *
 * It makes no MPI call, does no I/O and never exits, so every rank can run it
 * and stop on its own. Returns 0 when the run can go ahead; otherwise non-zero,
 * with a message that names the key written into msg.
 */
int cuqdyn_check_run_config(const CuqdynConf *conf, const struct SacessConf *sacess, const CuqdynData *data, char *msg,
                            size_t msg_len);

/*
 * Prints to out the settings that the chosen solver does not use. Returns how
 * many there were. Only one rank should call it.
 */
int cuqdyn_print_config_warnings(const struct SacessConf *sacess, FILE *out);

#endif // RUN_CONFIG_H
