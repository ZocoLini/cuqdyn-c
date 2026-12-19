#pragma once

#include <stdio.h>

#ifndef EXAMPLES_DIR
#error "EXAMPLES_DIR must point at example-files/ (set by tests/CMakeLists.txt)"
#endif

/// Path to a file of an example: example_file("sir-partobs", "data.txt").
static const char *example_file(const char *model, const char *file)
{
    static char paths[4][512];
    static int next = 0;

    char *path = paths[next];
    next = (next + 1) % 4;

    snprintf(path, sizeof(paths[0]), EXAMPLES_DIR "/%s/%s", model, file);

    return path;
}

/// The configuration of an example for this build: SaCeSS with MPI, eSS without it.
#ifdef MPI
static const char *example_conf(const char *model) { return example_file(model, "sacess_cuqdyn.json"); }
#else
static const char *example_conf(const char *model) { return example_file(model, "ess_cuqdyn.json"); }
#endif

static const char *example_data(const char *model) { return example_file(model, "data.txt"); }
