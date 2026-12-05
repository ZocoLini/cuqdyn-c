#include <assert.h>
#include <stdio.h>

#include "config.h"
#include "data_reader.h"
#include "example_files.h"
#include "run_config.h"

/// Every shipped example must pass the pre-run check in this build, with the -s
/// file the build needs.
static const char *EXAMPLES[] = {
        "alpha-pinene", "alpha-pinene-partobs", "linear-cascade-partobs", "linear-cascade3-partobs",
        "logistic",     "lotka-volterra",       "lotka-volterra-partobs", "nfkb-partobs",
        "sir-partobs",
};

int main()
{
    for (size_t i = 0; i < sizeof(EXAMPLES) / sizeof(EXAMPLES[0]); i++)
    {
        const char *model = EXAMPLES[i];
        CuqDynContext context = init_cuqdyn_context_from_file(example_conf(model), example_solver_override(model));
        assert(context != NULL);

        CuqdynData data;
        assert(read_data_file(example_data(model), &data) == 0);

        char msg[512] = "";
        const int rc =
                cuqdyn_check_run_config(get_cuqdyn_conf(context), get_sacess_conf(context), &data, msg, sizeof(msg));
        if (rc != 0)
        {
            fprintf(stderr, "%s: %s\n", model, msg);
        }
        assert(rc == 0);

        destroy_cuqdyn_data(&data);
        destroy_cuqdyn_context(context);
    }

    return 0;
}
