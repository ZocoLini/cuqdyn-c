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
                               "    |                 |-c example-files/logistic/cuqdyn.json\n"
                               " -s               | Str  | Optional JSON file whose opt_solver replaces the -c one     "
                               "    |                 |-s example-files/logistic/sacess-mpi.json\n"
                               " -d               | Str  | Path to the data file (Supports text and .mat files)        "
                               "    |                 |-d data/lotka_volterra.txt\n"
                               " -o               | Str  | Defines the output folder for the results                   "
                               "    | output/         |-o output\n"
                               "\n"
                               "Usage: %s <command> [options]...\n";


    printf(help_message, argv[0]);
    return 0;
}
