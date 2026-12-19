cuqdyn_module_version(sacess)

file(GLOB SRC_C CONFIGURE_DEPENDS
        src/input_module/*.c
        src/output/*.c
        src/structure_data/*.c
        src/method_module/*.c
        src/method_module/DE/*.c
        src/method_module/eSS/*.c
        src/*.c
)

file(GLOB SRC_FORTRAN CONFIGURE_DEPENDS
        src/method_module_fortran/eSS/*.f90
        src/method_module_fortran/eSS/localsolvers/*.f90
        src/method_module_fortran/eSS/localsolvers/dhc/*.f90
        src/method_module_fortran/eSS/localsolvers/nl2sol/*.f90
        src/method_module_fortran/eSS/localsolvers/nl2sol/src_nl2sol/*.f
)

add_library(sacess
        ${SRC_C}
        ${SRC_FORTRAN}
)

add_dependencies(sacess sacess_version)

target_include_directories(sacess
        PUBLIC
        include
        generated
        benchmarks

        include/method_module_fortran

        ${GSL_INCLUDE_DIR}
)

target_link_libraries(sacess
        PUBLIC
        SUNDIALS::nvecserial
        SUNDIALS::cvodes
        SUNDIALS::sunmatrixdense

        ${GSL_LIBRARY}
)

# The log facility (output/sacess_log.h) prints only in Debug builds, which
# covers the debug and asan build types. It reaches the Fortran sources
# through -cpp. Not named DEBUG: that switches on the per-evaluation prints
# in cuqdyn-c.
target_compile_definitions(sacess PRIVATE $<$<CONFIG:Debug>:SACESS_LOG_ENABLED>)

# PUBLIC: the definition changes the layout of the structures in the headers,
# which everything that includes them has to see the same way.
if(CUQDYN_MPI)
    target_compile_definitions(sacess PUBLIC MPI)
endif()
