#pragma once

/*
 * One place for what sacess prints.
 *
 * INFO, WARNING and DEBUG messages go to stderr as "[sacess] LEVEL p<rank>: ...".
 * They are compiled only where SACESS_LOG_ENABLED is defined, which the sacess
 * CMakeLists does for Debug builds (debug and asan), so a release build prints
 * nothing from sacess. A disabled call does not evaluate its arguments.
 *
 * verbose and iterprint still decide which messages are produced; the build
 * type decides whether any are compiled in.
 *
 * sacess_fatal is always on: it prints "ERROR: ..." to stderr and exits with
 * status 1, in every build type.
 */

#define SACESS_LOG_LEVEL_DEBUG 0
#define SACESS_LOG_LEVEL_INFO 1
#define SACESS_LOG_LEVEL_WARNING 2

/// The process id the messages are tagged with: the rank in MPI_COMM_WORLD, 0 in a serial run.
void sacess_log_set_process(int idp);

/// Prints only when sacess itself was compiled with SACESS_LOG_ENABLED; use
/// the macros below, which also skip evaluating the arguments.
void sacess_log_write(int level, const char *fmt, ...) __attribute__((format(printf, 2, 3)));

_Noreturn void sacess_fatal(const char *fmt, ...) __attribute__((format(printf, 1, 2)));

/*
 * Entry points for Fortran: a BIND(C) interface cannot describe a variadic
 * function, and Fortran text is never used as a format string. Both are
 * compiled in every build type; sacess_log_message prints only when
 * SACESS_LOG_ENABLED is defined.
 */
void sacess_log_message(int level, const char *msg);
_Noreturn void sacess_fatal_message(const char *msg);

#ifdef SACESS_LOG_ENABLED
#define SACESS_LOG_DEBUG(...) sacess_log_write(SACESS_LOG_LEVEL_DEBUG, __VA_ARGS__)
#define SACESS_LOG_INFO(...) sacess_log_write(SACESS_LOG_LEVEL_INFO, __VA_ARGS__)
#define SACESS_LOG_WARNING(...) sacess_log_write(SACESS_LOG_LEVEL_WARNING, __VA_ARGS__)
#else
#define SACESS_LOG_DEBUG(...) ((void) 0)
#define SACESS_LOG_INFO(...) ((void) 0)
#define SACESS_LOG_WARNING(...) ((void) 0)
#endif
