#include "config.h"

#include <unistd.h>

static CuqDynContext context = NULL;

CuqDynContext init_cuqdyn_context_from_file(const char *config, const char *solver_override)
{
#ifdef CUQDYN_DEBUG_LOG
    cuqdyn_rs_set_debug_log(1);
#endif
    context = build_cuqdyn_context_from_file(config, solver_override);
    return context;
}

CuqDynContext get_cuqdyn_context() { return context; }
