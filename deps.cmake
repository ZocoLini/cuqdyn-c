include(FetchContent)

### Building GSL dependency ###

find_package(GSL 2.7)

if(NOT GSL_FOUND)
    set(GSL_DISABLE_TESTS 1)
    FetchContent_Declare(
        gsl
        GIT_REPOSITORY https://github.com/ampl/gsl.git
        GIT_TAG v2.7.0
        GIT_SHALLOW TRUE
    )
    FetchContent_MakeAvailable(gsl)
    set(GSL_INCLUDE_DIR ${gsl_SOURCE_DIR} ${gsl_BINARY_DIR})
    set(GSL_LIBRARY "gsl")
else()
    set(GSL_LIBRARY "GSL::gsl")
endif()

### CVODES library type ###

# A dependency that used to be configured here, before CVODES, left
# BUILD_SHARED_LIBS off in the cache through its option(). CVODES defaults it
# on; pinning both keeps CVODES building the static libraries only, as before.
set(BUILD_SHARED_LIBS OFF CACHE BOOL "" FORCE)
set(BUILD_STATIC_LIBS ON CACHE BOOL "" FORCE)

### Building v7.30 of CVODES ###

set(EXAMPLES_ENABLE_C OFF CACHE BOOL "" FORCE)
set(EXAMPLES_INSTALL OFF CACHE BOOL "" FORCE)

FetchContent_Declare(
    cvodes
    URL
        https://github.com/LLNL/sundials/releases/download/v7.3.0/cvodes-7.3.0.tar.gz
    DOWNLOAD_EXTRACT_TIMESTAMP TRUE
)

FetchContent_MakeAvailable(cvodes)

### cuqdyn-rs ###

set(RUST_LIB_DIR "${PROJECT_SOURCE_DIR}/modules/cuqdyn-rs")
set(RUST_TARGET_DIR "${RUST_LIB_DIR}/target/release")

add_custom_target(
    rust_lib
    ALL
    COMMAND cargo build --release --locked
    WORKING_DIRECTORY ${RUST_LIB_DIR}
)
