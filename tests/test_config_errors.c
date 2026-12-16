#include <assert.h>
#include <stdio.h>
#include <string.h>

#include "config.h"
#include "data_reader.h"
#include "example_files.h"
#include "input/sacess_conf.h"
#include "run_config.h"

#ifndef TEST_DATA_DIR
#error "TEST_DATA_DIR must point at tests/data/ (set by tests/CMakeLists.txt)"
#endif

#define BAD TEST_DATA_DIR "/bad-configs/"

/// The reader itself must refuse the file: context is NULL, and Rust has
/// printed the file, the key and the reason.
static void expect_reader_error(const char *config, const char *solver_override)
{
    CuqDynContext context = init_cuqdyn_context_from_file(config, solver_override);
    if (context != NULL)
    {
        fprintf(stderr, "%s was accepted\n", config);
    }
    assert(context == NULL);
}

/// read_data_file itself must refuse the file.
static void expect_data_error(const char *data_file)
{
    CuqdynData data;
    const int rc = read_data_file(data_file, &data);
    if (rc == 0)
    {
        fprintf(stderr, "%s was read\n", data_file);
    }
    assert(rc != 0);
}

/// The file reads, but the pre-run check refuses it with a message naming key.
static void expect_check_error(const char *config, const char *solver_override, const char *data_file, const char *key)
{
    CuqDynContext context = init_cuqdyn_context_from_file(config, solver_override);
    assert(context != NULL);

    CuqdynData data;
    assert(read_data_file(data_file, &data) == 0);

    char msg[512] = "";
    const int rc = cuqdyn_check_run_config(get_cuqdyn_conf(context), get_sacess_conf(context), &data, msg, sizeof(msg));
    printf("%s: %s\n", config, msg);
    assert(rc != 0);
    assert(strstr(msg, key) != NULL);

    destroy_cuqdyn_data(&data);
    destroy_cuqdyn_context(context);
}

/// The settings the solver does not use: one warning each, and none in the
/// shipped files.
static void check_warnings(void)
{
    CuqDynContext context = init_cuqdyn_context_from_file(example_file("logistic", "ess_cuqdyn.json"), NULL);
    assert(context != NULL);
    SacessConf conf = *get_sacess_conf(context);
    assert(cuqdyn_print_config_warnings(&conf, false, stdout) == 0);
    conf.dim_ref = 10;
    assert(cuqdyn_print_config_warnings(&conf, false, stdout) == 0);
    conf.has_parallelization = 1;
    assert(cuqdyn_print_config_warnings(&conf, false, stdout) == 1);
    destroy_cuqdyn_context(context);

    context = init_cuqdyn_context_from_file(example_file("logistic", "sacess_cuqdyn.json"), NULL);
    assert(context != NULL);
    conf = *get_sacess_conf(context);
    assert(cuqdyn_print_config_warnings(&conf, true, stdout) == 0);
    conf.dim_ref = 10;
    assert(cuqdyn_print_config_warnings(&conf, true, stdout) == 1);
    // Without parallel_fits and sacess_workers it runs the eSS, which does use it.
    assert(cuqdyn_print_config_warnings(&conf, false, stdout) == 0);
    destroy_cuqdyn_context(context);
}

/// One split of the processes: the number of groups, or 0 and a message with key.
static void check_groups(int fits, int workers, long nproc, long refits, long expected, const char *key)
{
    const ParallelOptions options = {fits, workers};
    char msg[512] = "";
    const long groups = cuqdyn_fit_groups(&options, nproc, refits, msg, sizeof(msg));
    if (groups != expected)
    {
        fprintf(stderr, "%d x %d, %ld processes, %ld refits: %ld groups, %ld expected. %s\n", fits, workers, nproc,
                refits, groups, expected, msg);
    }
    assert(groups == expected);
    assert(strstr(msg, key) != NULL);
}

static void check_process_split(void)
{
    // auto: as many refits at a time as possible
    check_groups(0, 0, 1, 30, 1, "");
    check_groups(0, 0, 3, 30, 3, "");
    check_groups(0, 0, 100, 30, 30, "");

    // 3 workers + 1 coordinator each
    check_groups(4, 3, 16, 30, 4, "");
    check_groups(1, 3, 4, 30, 1, "");
    check_groups(0, 3, 16, 30, 4, "");
    check_groups(4, 0, 16, 30, 4, "");
    check_groups(0, 3, 120, 30, 30, "");
    // One process each: the sequential eSS
    check_groups(12, 0, 12, 30, 12, "");

    const ParallelOptions automatic = {0, 0};
    const ParallelOptions only_fits = {4, 0};
    assert(!cuqdyn_uses_sacess(&automatic, 120, 30));
    assert(!cuqdyn_uses_sacess(&only_fits, 4, 4));
    assert(cuqdyn_uses_sacess(&only_fits, 16, 4));

    check_groups(0, 3, 3, 30, 0, "Use mpirun -np 4");
    check_groups(4, 3, 12, 30, 0, "Use mpirun -np 16");
    check_groups(0, 2, 3, 30, 0, "at least 3 workers, got 2");
    check_groups(3, 1, 6, 30, 0, "at least 3 workers, got 1");
    check_groups(1, 0, 3, 30, 0, "2 worker(s) + 1 coordinator");
    check_groups(4, 0, 12, 30, 0, "Use mpirun -np 16");
    check_groups(4, 0, 10, 30, 0, "Use mpirun -np 16");
    check_groups(31, 0, 31, 30, 0, "only 30 refits");
    check_groups(0, 3, 124, 30, 0, "Use mpirun -np 120");
}

int main()
{
    const char *lv = "lotka-volterra-partobs";

    // Values the reader refuses.
    expect_reader_error(BAD "sigma-zero.json", NULL);
    expect_reader_error(BAD "sigma-out-of-range.json", NULL);

    // Data files read_data_file refuses: no rows, a single column, and fewer
    // numbers than the header gives.
    expect_data_error(BAD "zero-rows.txt");
    expect_data_error(BAD "one-column.txt");
    expect_data_error(BAD "short.txt");

    // Lengths and shapes only the data can tell. lotka-volterra-partobs measures one state.
    expect_check_error(BAD "sigma-length.json", NULL, example_data(lv), "cuqdyn-c_options.cost.sigma");
    expect_check_error(BAD "weights-length.json", NULL, example_data(lv),
                       "cuqdyn-c_options.cost.observed_state_weights");
    // logistic has one state; lotka-volterra-partobs's data has two.
    expect_check_error(example_conf("logistic"), NULL, example_data(lv), "problem.ode_expr");
    expect_check_error(example_conf("logistic"), NULL, BAD "one-row.txt", "row");

    // The method has to be one this build runs.
#ifdef MPI
    expect_check_error(example_file("logistic", "ess_cuqdyn.json"), NULL, example_data("logistic"),
                       "opt_solver.method.global_search.solver");
    expect_check_error(example_conf("logistic"), BAD "sacess-no-parallelization.json", example_data("logistic"),
                       "opt_solver.parallelization");
#else
    expect_check_error(example_file("logistic", "sacess_cuqdyn.json"), NULL, example_data("logistic"),
                       "opt_solver.method.global_search.solver");
#endif

    check_warnings();
    check_process_split();

    return 0;
}
