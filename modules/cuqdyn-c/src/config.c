#include "config.h"

#include <unistd.h>

static CuqDynContext context = NULL;

CuqDynContext init_cuqdyn_context_from_file(const char *config, const char *solver_override)
{
    context = build_cuqdyn_context_from_file(config, solver_override);
    return context;
}

CuqDynContext get_cuqdyn_context() { return context; }
