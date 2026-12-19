#include <output/sacess_log.h>

#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>

static int log_idp = 0;

void sacess_log_set_process(int idp) { log_idp = idp; }

#ifdef SACESS_LOG_ENABLED
static const char *level_name(int level)
{
    switch (level)
    {
        case SACESS_LOG_LEVEL_DEBUG:
            return "DEBUG";
        case SACESS_LOG_LEVEL_WARNING:
            return "WARNING";
        default:
            return "INFO";
    }
}
#endif

void sacess_log_write(int level, const char *fmt, ...)
{
#ifdef SACESS_LOG_ENABLED
    // One fprintf per message, so lines from different ranks sharing a stderr
    // are not split in the middle.
    char msg[1024];
    va_list args;
    va_start(args, fmt);
    vsnprintf(msg, sizeof(msg), fmt, args);
    va_end(args);
    fprintf(stderr, "[sacess] %s p%d: %s\n", level_name(level), log_idp, msg);
#else
    (void) level;
    (void) fmt;
#endif
}

void sacess_fatal(const char *fmt, ...)
{
    char msg[1024];
    va_list args;
    va_start(args, fmt);
    vsnprintf(msg, sizeof(msg), fmt, args);
    va_end(args);
    fprintf(stderr, "ERROR: %s\n", msg);
    fflush(stderr);
    exit(1);
}

void sacess_log_message(int level, const char *msg) { sacess_log_write(level, "%s", msg); }

void sacess_fatal_message(const char *msg) { sacess_fatal("%s", msg); }
