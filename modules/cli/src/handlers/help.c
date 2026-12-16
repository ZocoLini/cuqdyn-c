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
                               " -pf,             | Int  | MPI: leave-one-out refits running at the same time          "
                               "    | auto            |-pf 4\n"
                               " --parallel-fits  |      |                                                             "
                               "    |                 |\n"
                               " -sw,             | Int  | MPI: workers of each SaCeSS, 3 or more, coordinator apart   "
                               "    | auto            |-sw 3\n"
                               " --sacess-workers |      |                                                             "
                               "    |                 |\n"
                               "\n"
                               "Each SaCeSS has its workers and one more process, the coordinator, so the run needs\n"
                               "-pf x (-sw + 1) processes: -pf 4 -sw 3 is for mpirun -np 16. With only one of them, the\n"
                               "other is calculated. The first fit, with all the data, takes all the processes.\n"
                               "Without any of them, every fit runs the sequential eSS.\n"
                               "They can also be given in the config file, in opt_solver.parallelization, as\n"
                               "parallel_fits and sacess_workers. The arguments take priority over the file.\n"
                               "\n"
                               "Usage: %s <command> [options]...\n";


    printf(help_message, argv[0]);
    return 0;
}
