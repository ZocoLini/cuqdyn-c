#include <assert.h>
#include <output/sacess_log.h>
#include <stdio.h>
#include <string.h>
#include <sys/wait.h>
#include <unistd.h>

// tests/CMakeLists.txt compiles this file with the same SACESS_LOG_ENABLED
// switch as sacess, so the expectation below follows the build type.

/// Runs fn with stderr sent to a temporary file, and returns what it wrote.
static void capture_stderr(void (*fn)(void), char *out, size_t out_len)
{
    FILE *tmp = tmpfile();
    assert(tmp != NULL);
    fflush(stderr);
    const int saved = dup(STDERR_FILENO);
    assert(saved >= 0);
    assert(dup2(fileno(tmp), STDERR_FILENO) >= 0);

    fn();

    fflush(stderr);
    assert(dup2(saved, STDERR_FILENO) >= 0);
    close(saved);

    const int sought = fseek(tmp, 0, SEEK_SET);
    assert(sought == 0);
    const size_t n = fread(out, 1, out_len - 1, tmp);
    out[n] = '\0';
    fclose(tmp);
}

static int evaluated = 0;

static int side_effect(void)
{
    evaluated++;
    return 7;
}

static void log_some(void)
{
    sacess_log_set_process(3);
    SACESS_LOG_INFO("x");
    SACESS_LOG_WARNING("w %d", 2);
    SACESS_LOG_DEBUG("d %d", side_effect());
    sacess_log_message(SACESS_LOG_LEVEL_INFO, "from fortran %d");
    sacess_log_set_process(0);
}

int main()
{
    char out[4096];
    capture_stderr(log_some, out, sizeof(out));
    printf("captured:\n%s--\n", out);

#ifdef SACESS_LOG_ENABLED
    assert(strcmp(out, "[sacess] INFO p3: x\n"
                       "[sacess] WARNING p3: w 2\n"
                       "[sacess] DEBUG p3: d 7\n"
                       "[sacess] INFO p3: from fortran %d\n") == 0);
    assert(evaluated == 1);
#else
    assert(out[0] == '\0');
    // A disabled call does not evaluate its arguments.
    assert(evaluated == 0);
#endif

    // sacess_fatal prints and exits with status 1 in every build type.
    fflush(stdout);
    int fds[2];
    assert(pipe(fds) == 0);
    const pid_t pid = fork();
    assert(pid >= 0);
    if (pid == 0)
    {
        close(fds[0]);
        dup2(fds[1], STDERR_FILENO);
        sacess_fatal("cannot open %s", "out/x");
    }
    close(fds[1]);
    char err[256];
    const ssize_t n = read(fds[0], err, sizeof(err) - 1);
    assert(n > 0);
    err[n] = '\0';
    close(fds[0]);
    int status = 0;
    assert(waitpid(pid, &status, 0) == pid);
    printf("fatal: %s", err);
    assert(WIFEXITED(status) && WEXITSTATUS(status) == 1);
    assert(strcmp(err, "ERROR: cannot open out/x\n") == 0);

    return 0;
}
