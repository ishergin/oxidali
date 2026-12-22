#include "boot_app.h"
#include "boot_store.h"
#include "flash_port.h"

unsigned boot_choose(BootSlotValid valid, bool *trial) {
    BootPlan plan = boot_decide(boot_stored(), valid);
    if (plan.store && !boot_store(plan.state)) plan = boot_decide_unstored(plan, valid);
    *trial = plan.state.trial;
    return plan.state.slot;
}

bool boot_app_on_trial(void) {
    return boot_stored().trial;
}

bool boot_app_confirm(void) {
    return boot_store(boot_state_confirmed(boot_stored(), flash_running_slot()));
}

bool boot_app_try_other(void) {
    unsigned other = BOOT_FIRST_SLOT + BOOT_SECOND_SLOT - flash_running_slot();
    return boot_store(boot_state_trial(boot_stored(), other));
}
