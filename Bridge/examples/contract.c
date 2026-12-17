/* Compile against the standalone static library. No platform SDK headers. */
#include "ExtensionRuntime.h"
#include <stdio.h>
#include <string.h>

int main(void) {
    if (er_runtime_abi_version() != ER_ABI_VERSION)
        return 1;
    char *contract = er_runtime_contract_json();
    if (!contract)
        return 2;
    puts(contract);
    er_runtime_string_free(contract);
    char *digest = er_runtime_fingerprint((const uint8_t *)"abc", 3);
    int matched =
        digest &&
        !strcmp(digest, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    er_runtime_string_free(digest);
    if (!matched)
        return 4;
    ERInvocation invocation = {.adapter = "cloudstream", .request = {(const uint8_t *)"{}", 2}};
    ERHostServices services = {.cache = er_program_cache_new(), .device = {2, 0}};
    ERExecutionPolicy policy = {.timezoneMode = ER_TIMEZONE_UTC};
    ERResult reply = er_runtime_execute(&invocation, &services, &policy);
    ERExecution *run = er_execution_create(&invocation, &services, &policy);
    ERResult terminal = {0};
    if (er_execution_resume(run, &terminal) != -1 || terminal.code != ER_INVALID_REQUEST)
        return 5;
    er_runtime_string_free(terminal.data);
    er_execution_destroy(run);
    if (er_executor_create(2, 1))
        return 6;
    er_program_cache_free(services.cache);
    int rejected = reply.code == ER_INVALID_REQUEST && !reply.changed && reply.data &&
                   reply.length == strlen(reply.data);
    er_runtime_string_free(reply.data);
    return rejected ? 0 : 3;
}
