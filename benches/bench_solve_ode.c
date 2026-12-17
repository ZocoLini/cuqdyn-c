#include <stdio.h>

#include "bench_options.h"
#include "bench_wrapper.h"
#include "config.h"

int main(int argc, char **argv)
{
    if (argc != 2)
    {
        fprintf(stderr, "Usage: %s <config.json>\n", argv[0]);
        return 1;
    }

    CuqDynContext context = init_cuqdyn_context_from_file(argv[1], NULL);
    if (context == NULL)
    {
        return 1;
    }

    BenchFunc funcs[] = {};

    BenchOptions *options = create_bench_options("Solve ODE", funcs, sizeof(funcs) / sizeof(funcs[0]));

    run_benchmark(options);

    destroy_cuqdyn_context(context);

    return 0;
}
