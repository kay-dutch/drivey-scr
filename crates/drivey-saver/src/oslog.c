/* Mirror a log line to the unified log, readable with
 *   log show --predicate 'subsystem == "com.kay-dutch.drivey"'
 * The text is marked public so it is not redacted to <private>. */
#include <os/log.h>

static os_log_t drivey_log;

void drivey_os_log(const char *message) {
    if (drivey_log == NULL) {
        drivey_log = os_log_create("com.kay-dutch.drivey", "saver");
    }
    os_log_with_type(drivey_log, OS_LOG_TYPE_DEFAULT, "%{public}s", message);
}
