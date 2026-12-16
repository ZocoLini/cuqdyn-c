#include <stdio.h>

#include "handlers/handlers.h"

int handle_help(int argc, char *argv[]);

Handler create_help_handler()
{
    Handler handler;
    handler.handle = handle_help;
    return handler;
}

int handle_help(int argc, char *argv[])
{
    const char *help_message = "- [ Commands ] -\n"
                               "\n"
                               " Command   | Description                                                         \n"
                               "==========+======================================================================\n"
                               " solve     | Solves the given problem with the given configuration and data      \n"
                               " version   | Displays the current version of the tool                            \n"
                               " help      | Displays this help message                                          \n"
                               "\n"
                               "- [ Solve command options ] -\n"
                               "\n"
                               " Options Short    | Type | Description                                                 "
                               "    | Default value   |Example\n"
                               " =================+======+============================================================="
                               "====+=================+=====================================\n"
                               " -c               | Str  | Path to the cuqdyn JSON config file                         "
                               "    |                 |-c example-files/logistic/ess_cuqdyn.json\n"
                               " -s               | Str  | Optional JSON file whose opt_solver replaces the -c one     "
                               "    |                 |-s opt_solver.json\n"
                               " -d               | Str  | Path to the data file (Supports text and .mat files)        "
                               "    |                 |-d data/lotka_volterra.txt\n"
                               " -o               | Str  | Output folder, created by the program. It must not exist    "
                               "    | output/         |-o output\n"
                               " -p,              | Int  | MPI: leave-one-out refits running at the same time          "
                               "    | auto            |-p 4\n"
                               " --parallel-fits  |      |                                                             "
                               "    |                 |\n"
                               " -sw,             | Int  | MPI: workers of each SaCeSS, 3 or more, coordinator apart   "
                               "    | auto            |-sw 3\n"
                               " --sacess-workers |      |                                                             "
                               "    |                 |\n"
                               "\n"
                               "Each SaCeSS has its workers and one more process, the coordinator, so the run needs\n"
                               "-p x (-sw + 1) processes: -p 4 -sw 3 is for mpirun -np 16. With only one of them, the\n"
                               "other is calculated. They can also be given in the config file, in\n"
                               "opt_solver.parallelization, as parallel_fits and sacess_workers. The arguments take\n"
                               "priority over the file.\n"
                               "\n"
                               "Usage: %s <command> [options]...\n";


    printf(help_message, argv[0]);
    return 0;
}
