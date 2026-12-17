#ifndef INPUT_MODULE_H
#define INPUT_MODULE_H

#include <input/sacess_conf.h>
#include <method_module/structure_paralleltestbed.h>

/// Copies the settings into exptotal, and checks that this build can run them.
/// Returns 1 on success and 0 on error.
int load_configuration(const SacessConf *conf, experiment_total *exptotal);

#endif // INPUT_MODULE_H
