set(CUQDYN_TEST_SANITIZER_ENV
    "ASAN_OPTIONS=detect_stack_use_after_return=1:strict_string_checks=1:detect_leaks=1:intercept_strndup=0"
    "LSAN_OPTIONS=suppressions=${CMAKE_CURRENT_SOURCE_DIR}/lsan-mpi.supp"
    "UBSAN_OPTIONS=print_stacktrace=1"
)

set(CUQDYN_MPI_TESTS test_ess_solver test_random_scale test_cuqdyn_algo)
set(CUQDYN_MPI_NPROCS 1 4 17 32)

if(CUQDYN_MPI)
    find_package(MPI REQUIRED COMPONENTS C)
endif()

foreach(
    test_name
    test_matlab
    test_ode_solver
    test_matrix_array_get_median
    test_get_matrix_cols_median
    test_ess_solver
    test_ess_obj_function
    test_nl2sol
    test_dhc
    test_random_scale
    test_cuqdyn_algo
    test_context_and_config
    test_example_configs
    test_config_errors
    test_sacess_log
)
    add_executable(${test_name} ${test_name}.c)
    target_link_libraries(${test_name} cuqdyn-c)
    target_compile_options(${test_name} PRIVATE -O0 -g -UNDEBUG)
    target_compile_definitions(
        ${test_name}
        PRIVATE
            EXAMPLES_DIR="${CMAKE_SOURCE_DIR}/example-files"
            TEST_DATA_DIR="${CMAKE_CURRENT_SOURCE_DIR}/data"
    )

    set(registered)

    if(CUQDYN_MPI AND test_name IN_LIST CUQDYN_MPI_TESTS)
        foreach(np ${CUQDYN_MPI_NPROCS})
            # --oversubscribe: Open MPI refuses more ranks than cores, and
            # CI runners are small.
            add_test(
                NAME ${test_name}_np${np}
                COMMAND
                    ${MPIEXEC_EXECUTABLE} ${MPIEXEC_NUMPROC_FLAG} ${np}
                    --oversubscribe $<TARGET_FILE:${test_name}>
            )
            list(APPEND registered ${test_name}_np${np})
        endforeach()
    else()
        add_test(NAME ${test_name} COMMAND ${test_name})
        list(APPEND registered ${test_name})
    endif()

    if(CUQDYN_SANITIZE)
        set_tests_properties(
            ${registered}
            PROPERTIES ENVIRONMENT "${CUQDYN_TEST_SANITIZER_ENV}"
        )
    endif()
endforeach()

# test_random_scale looks at the solutions that sacess generates
target_link_options(
    test_random_scale
    PRIVATE
        "LINKER:--wrap=randomtonormal_"
        "LINKER:--wrap=__common_functions_MOD_random_vector_seed"
        "LINKER:--wrap=__common_functions_MOD_random_vector_5"
)

# test_nl2sol counts the calls of the library to obj_jacobian
if(NOT CUQDYN_MPI)
    target_link_options(test_nl2sol PRIVATE "LINKER:--wrap=obj_jacobian")
endif()

# test_sacess_log checks the log output of the build it is in, so it sees the
# same switch as sacess.
target_compile_definitions(
    test_sacess_log
    PRIVATE $<$<CONFIG:Debug>:SACESS_LOG_ENABLED>
)

add_test(
    NAME test_module_version
    COMMAND bash ${CMAKE_CURRENT_SOURCE_DIR}/test_module_version.sh
)

set(cli_conf ess_cuqdyn.json)
if(CUQDYN_MPI)
    set(cli_conf sacess_cuqdyn.json)
    set(cli_launch
        ${MPIEXEC_EXECUTABLE}
        ${MPIEXEC_NUMPROC_FLAG}
        4
        --oversubscribe
    )
endif()
add_test(
    NAME test_output_dir
    COMMAND
        bash ${CMAKE_CURRENT_SOURCE_DIR}/test_output_dir.sh
        ${CMAKE_SOURCE_DIR}/example-files/logistic ${cli_conf} ${cli_launch}
        $<TARGET_FILE:cli>
)
add_test(
    NAME test_process_split
    COMMAND
        bash ${CMAKE_CURRENT_SOURCE_DIR}/test_process_split.sh
        ${CMAKE_SOURCE_DIR}/example-files/logistic ${cli_conf} ${cli_launch}
        $<TARGET_FILE:cli>
)
if(CUQDYN_SANITIZE)
    set_tests_properties(
        test_output_dir
        test_process_split
        PROPERTIES ENVIRONMENT "${CUQDYN_TEST_SANITIZER_ENV}"
    )
endif()

find_package(Python3 COMPONENTS Interpreter)
if(Python3_Interpreter_FOUND)
    add_test(
        NAME test_converter
        COMMAND
            ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/test_converter.py
            ${CMAKE_SOURCE_DIR}
    )
endif()

# Only in the serial build: both builds would use the same directory.
find_program(CARGO cargo)
if(CARGO AND NOT CUQDYN_MPI)
    add_test(
        NAME cuqdyn_rs_cargo_test
        COMMAND ${CARGO} test --release --locked
        WORKING_DIRECTORY ${CMAKE_SOURCE_DIR}/modules/cuqdyn-rs
    )
endif()
