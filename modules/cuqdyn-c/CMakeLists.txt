cuqdyn_module_version(cuqdyn-c)

file(GLOB LIB_SRC CONFIGURE_DEPENDS src/*.c)

add_library(cuqdyn-c ${LIB_SRC})
add_dependencies(cuqdyn-c rust_lib cuqdyn_c_version)
target_compile_options(cuqdyn-c PRIVATE -Werror=implicit-function-declaration)
# Debug builds print the messages of cuqdyn-rs, as sacess does with its own.
target_compile_definitions(cuqdyn-c PRIVATE $<$<CONFIG:Debug>:CUQDYN_DEBUG_LOG>)

if(CUQDYN_MPI)
    target_compile_definitions(cuqdyn-c PUBLIC MPI)
endif()

target_include_directories(
    cuqdyn-c
    PUBLIC
        include
        generated
        ${cvodes_BINARY_DIR}/include
        ${muparser_SOURCE_DIR}/include
        ${RUST_LIB_DIR}/include
)

target_link_directories(cuqdyn-c PUBLIC ${RUST_TARGET_DIR})

target_link_libraries(cuqdyn-c PUBLIC sacess cuqdyn_rs SUNDIALS::core)
