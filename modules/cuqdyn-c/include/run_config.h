#ifndef RUN_CONFIG_H
#define RUN_CONFIG_H

#include <stdbool.h>
#include <stddef.h>
#include <stdio.h>

#include "config.h"
#include "data_reader.h"

/*
 * Checks the configuration against the data before any fit. Returns 0 if it is
 * right; if not, msg says what is wrong. It can be called from every rank.
 */
int cuqdyn_check_run_config(const CuqdynConf *conf, const struct SacessConf *sacess, const CuqdynData *data, char *msg,
                            size_t msg_len);

/*
 * Number of fits that run in parallel, one for each group of processes. Without
 * options every fit is the sequential eSS. With SaCeSS, nproc must be
 * parallel_fits * (sacess_workers + 1). Returns 0 if the split is not possible,
 * and msg says why.
 */
long cuqdyn_fit_groups(const ParallelOptions *options, long nproc, long refits, char *msg, size_t msg_len);

/// Whether the fits run SaCeSS or the sequential eSS.
bool cuqdyn_uses_sacess(const ParallelOptions *options, long nproc, long groups);

/// Prints the solver and the processes of each fit. Only for one rank.
void cuqdyn_print_fit_groups(long nproc, long refits, long groups, bool sacess, FILE *out);

/// Prints the settings that the solver does not use, and returns how many. Only for one rank.
int cuqdyn_print_config_warnings(const struct SacessConf *sacess, bool runs_sacess, FILE *out);

#endif // RUN_CONFIG_H
