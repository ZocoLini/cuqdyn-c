#ifndef INPUT_MODULE_H
#define INPUT_MODULE_H

#include <input/sacess_conf.h>
#include <method_module/structure_paralleltestbed.h>

/// Copies the settings cuqdyn has read and validated into exptotal, and checks
/// that this build can run the method they ask for. Returns 1 on success; on
/// failure it prints the reason to stderr (rank 0 only) and returns 0.
int load_configuration(const SacessConf *conf, experiment_total *exptotal);

#endif // INPUT_MODULE_H
