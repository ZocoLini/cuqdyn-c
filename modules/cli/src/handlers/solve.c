#include "handlers/solve.h"

#include <config.h>
#include <errno.h>
#include <getopt.h>
#include <limits.h>
#include <nvector/nvector_serial.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sunmatrix/sunmatrix_dense.h>
#include <sys/stat.h>
#include <unistd.h>

#include "cuqdyn.h"
#include "handlers/handlers.h"

#ifdef MPI
#include <mpi.h>
#endif

int handle_solve(int argc, char *argv[]);
bool read_split_option(const char *name, const char *text, int *value);
bool create_output_dir(const char *path);
void remove_empty_output_dir(void);
void print_matrix(SUNMatrix mat, FILE *output_file, char *name);
void print_transposed_matrix(TransposedStates mat, FILE *output_file, char *name);
void print_vector(N_Vector vec, FILE *output_file, char *name);
void print_observed_idx(const CuqdynResult *result, FILE *output_file);
void print_uq_bands(const UqBands *bands, FILE *output_file, const char *suffix);

static const char *created_output_dir = NULL;

Handler create_solve_handler()
{
    Handler handler;
    handler.handle = handle_solve;
    return handler;
}

int handle_solve(int argc, char *argv[])
{
    int opt;
    char *data_file = NULL;
    char *cuqdyn_config_file = NULL;
    char *sacess_config_file = NULL;
    char *output_dir = NULL;
    // -1: not given, the file decides
    int parallel_fits = -1;
    int sacess_workers = -1;

    // getopt_long_only, so that -pf and -sw are options of two letters.
    static const struct option long_options[] = {
            {"parallel-fits", required_argument, NULL, 'p'},
            {"pf", required_argument, NULL, 'p'},
            {"sacess-workers", required_argument, NULL, 'w'},
            {"sw", required_argument, NULL, 'w'},
            {NULL, 0, NULL, 0},
    };

    while ((opt = getopt_long_only(argc, argv, "d:c:s:o:f:", long_options, NULL)) != -1)
    {
        switch (opt)
        {
            case 'd':
                data_file = optarg;
                break;
            case 'c':
                cuqdyn_config_file = optarg;
                break;
            case 's':
                sacess_config_file = optarg;
                break;
            case 'o':
                output_dir = optarg;
                break;
            case 'p':
                if (!read_split_option("--parallel-fits", optarg, &parallel_fits))
                    return 1;
                break;
            case 'w':
                if (!read_split_option("--sacess-workers", optarg, &sacess_workers))
                    return 1;
                break;
            default:
                fprintf(stderr, "ERROR: Wrong arguments, do %s help to see how to use it\n", argv[0]);
                return 1;
        }
    }

    if (cuqdyn_config_file == NULL)
    {
        fprintf(stderr, "ERROR: cuqdyn config file not specified. Use -c option.\n");
        return 1;
    }

    if (output_dir == NULL)
        output_dir = "output/";

    if (data_file == NULL)
    {
        fprintf(stderr, "ERROR: Data file not specified. Use -d option.\n");
        return 1;
    }

    // -s is optional: its opt_solver replaces the one in the -c file.
    if (init_cuqdyn_context_from_file(cuqdyn_config_file, sacess_config_file) == NULL)
    {
        fprintf(stderr, "ERROR: Failed to read the configuration\n");
        return 1;
    }

#ifdef MPI
    // The arguments take priority over the file, each one on its own.
    CuqdynConf *conf = get_cuqdyn_conf(get_cuqdyn_context());
    if (parallel_fits != -1)
        conf->parallel.parallel_fits = parallel_fits;
    if (sacess_workers != -1)
        conf->parallel.sacess_workers = sacess_workers;
#else
    if (parallel_fits != -1 || sacess_workers != -1)
    {
        fprintf(stderr, "ERROR: --parallel-fits and --sacess-workers need the MPI build\n");
        return 1;
    }
#endif

#ifdef MPI
    int err = MPI_Init(&argc, &argv);

    if (err != MPI_SUCCESS)
    {
        fprintf(stderr, "MPI_Init failed\n");
        exit(1);
    }
#endif

#ifdef MPI
    int rank, nproc;
    err = MPI_Comm_size(MPI_COMM_WORLD, &nproc);

    if (err != MPI_SUCCESS)
    {
        fprintf(stderr, "MPI_COMM_WORLD failed\n");
        exit(1);
    }

    MPI_Comm_rank(MPI_COMM_WORLD, &rank);
#else
    int rank = 0;
    int nproc = 1;
#endif

    // Only rank 0 creates the directory, the rest wait for the result.
    int output_ready = rank == 0 ? create_output_dir(output_dir) : 0;
#ifdef MPI
    MPI_Bcast(&output_ready, 1, MPI_INT, 0, MPI_COMM_WORLD);
#endif

    if (!output_ready)
    {
#ifdef MPI
        MPI_Finalize();
#endif
        return rank == 0 ? 1 : 0;
    }

    CuqdynResult *cuqdyn_result = cuqdyn_algo(data_file, output_dir);

    if (cuqdyn_result == NULL)
    {
#ifdef MPI
        MPI_Finalize();
#endif
        return rank == 0 ? 1 : 0;
    }

    if (rank == 0)
    {

        N_Vector params_median = cuqdyn_result->predicted_params_median;
        TransposedStates data_median = cuqdyn_result->predicted_data_median;

        N_Vector times = cuqdyn_result->times;

        const size_t output_file_path_len = strlen(output_dir) + strlen("/cuqdyn-results.txt") + 1;
        char *output_file_path = malloc(output_file_path_len);
        snprintf(output_file_path, output_file_path_len, "%s/cuqdyn-results.txt", output_dir);

        FILE *output_file = fopen(output_file_path, "w");
        if (output_file == NULL)
        {
            fprintf(stderr, "ERROR: cannot write to %s\n", output_file_path);
            free(output_file_path);
            return 1;
        }

        print_vector(params_median, output_file, "Params");
        print_transposed_matrix(data_median, output_file, "Data");
        print_vector(times, output_file, "Times");

        // CUQDyn1_Plus additions. Observed states carry conformal bands and the
        // rest delta-method ones, so the reader needs to know which is which.
        print_observed_idx(cuqdyn_result, output_file);

        if (cuqdyn_result->parameters_init != NULL)
        {
            print_vector(cuqdyn_result->parameters_init, output_file, "ParamsInit");
        }
        if (cuqdyn_result->media_tot != NULL)
        {
            print_transposed_matrix(cuqdyn_result->media_tot, output_file, "MediaTot");
        }
        print_uq_bands(&cuqdyn_result->fim, output_file, "fim");
        print_uq_bands(&cuqdyn_result->hybrid, output_file, "hybrid");
        if (cuqdyn_result->loo_params != NULL)
        {
            print_matrix(cuqdyn_result->loo_params, output_file, "LooParams");
        }
        if (cuqdyn_result->resid_loo != NULL)
        {
            print_matrix(cuqdyn_result->resid_loo, output_file, "ResidLoo");
        }

        fclose(output_file);
        fprintf(stdout, "Results written to %s\n", output_file_path);

        free(output_file_path);
        destroy_cuqdyn_result(cuqdyn_result);
    }

#ifdef MPI
    MPI_Finalize();
#endif

    return 0;
}

/*
 * Reads a positive integer, or auto (0).
 */
bool read_split_option(const char *name, const char *text, int *value)
{
    if (strcmp(text, "auto") == 0)
    {
        *value = 0;
        return true;
    }

    char *end;
    const long number = strtol(text, &end, 10);
    if (end == text || *end != '\0' || number < 1 || number > INT_MAX)
    {
        fprintf(stderr, "ERROR: %s must be an integer >= 1 or auto, got %s\n", name, text);
        return false;
    }

    *value = (int) number;
    return true;
}

/*
 * Creates the output directory, and its parents if needed. It must not exist:
 * the results of a previous run are never overwritten.
 */
bool create_output_dir(const char *path)
{
    char *dir = strdup(path);
    if (dir == NULL)
    {
        fprintf(stderr, "ERROR: cannot create the output directory %s: %s\n", path, strerror(errno));
        return false;
    }

    size_t len = strlen(dir);
    while (len > 1 && dir[len - 1] == '/')
        dir[--len] = '\0';

    // If a parent cannot be created, the last mkdir fails and reports it.
    for (size_t i = 1; i < len; i++)
    {
        if (dir[i] == '/')
        {
            dir[i] = '\0';
            mkdir(dir, 0777);
            dir[i] = '/';
        }
    }

    const bool created = mkdir(dir, 0777) == 0;
    if (!created && errno == EEXIST)
        fprintf(stderr, "ERROR: the output directory %s is already used. Choose another one with -o.\n", path);
    else if (!created)
        fprintf(stderr, "ERROR: cannot create the output directory %s: %s\n", path, strerror(errno));

    free(dir);

    if (created)
    {
        created_output_dir = path;
        atexit(remove_empty_output_dir);
    }
    return created;
}

/*
 * A run that fails before writing anything leaves no directory, so the same -o
 * can be used again. It runs at exit because the algorithm may call exit().
 */
void remove_empty_output_dir(void)
{
    // rmdir does nothing if there is any file inside.
    rmdir(created_output_dir);
}

/*
 * One covariance variety, as Q_low_<suffix> and friends. cov_p and std_y are
 * skipped when that covariance could not be built.
 */
void print_uq_bands(const UqBands *bands, FILE *output_file, const char *suffix)
{
    char name[32];

    snprintf(name, sizeof(name), "Q_low_%s", suffix);
    print_matrix(bands->q_low, output_file, name);
    snprintf(name, sizeof(name), "Q_up_%s", suffix);
    print_matrix(bands->q_up, output_file, name);

    if (bands->cov_p != NULL)
    {
        snprintf(name, sizeof(name), "CovP_%s", suffix);
        print_matrix(bands->cov_p, output_file, name);
    }
    if (bands->std_y != NULL)
    {
        snprintf(name, sizeof(name), "StdY_%s", suffix);
        print_transposed_matrix(bands->std_y, output_file, name);
    }
}

void print_matrix(SUNMatrix mat, FILE *output_file, char *name)
{
    fprintf(output_file, "[%s]\n", name);
    fprintf(output_file, "%ld %ld\n", SM_ROWS_D(mat), SM_COLUMNS_D(mat));

    for (int i = 0; i < SM_ROWS_D(mat); i++)
    {
        for (int j = 0; j < SM_COLUMNS_D(mat); j++)
        {
            fprintf(output_file, "%.17g ", SM_ELEMENT_D(mat, i, j));
        }
        fprintf(output_file, "\n");
    }
}

void print_transposed_matrix(TransposedStates mat, FILE *output_file, char *name)
{
    fprintf(output_file, "[%s]\n", name);
    fprintf(output_file, "%ld %ld\n", SM_COLUMNS_D(mat), SM_ROWS_D(mat));

    for (int i = 0; i < SM_COLUMNS_D(mat); i++)
    {
        for (int j = 0; j < SM_ROWS_D(mat); j++)
        {
            fprintf(output_file, "%.17g ", SM_ELEMENT_D(mat, j, i));
        }
        fprintf(output_file, "\n");
    }
}

/// 0-based indices of the measured states, so a reader can tell which bands are
/// conformal and which come from the delta method.
void print_observed_idx(const CuqdynResult *result, FILE *output_file)
{
    fprintf(output_file, "[ObservedIdx]\n");
    fprintf(output_file, "%d\n", result->n_obs);
    for (int i = 0; i < result->n_obs; i++)
    {
        fprintf(output_file, "%d ", result->observed_idx[i]);
    }
    fprintf(output_file, "\n");
}

void print_vector(N_Vector vec, FILE *output_file, char *name)
{
    fprintf(output_file, "[%s]\n", name);
    fprintf(output_file, "%ld\n", NV_LENGTH_S(vec));
    for (int i = 0; i < NV_LENGTH_S(vec); i++)
    {
        fprintf(output_file, "%.17g ", NV_Ith_S(vec, i));
    }
    fprintf(output_file, "\n");
}
