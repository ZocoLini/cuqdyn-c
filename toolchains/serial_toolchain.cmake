set(CMAKE_C_COMPILER gcc)
set(CMAKE_CXX_COMPILER g++)
set(CMAKE_Fortran_COMPILER gfortran)
set(CMAKE_C_FLAGS "-O3 -MMD -DGNU -w")
set(CMAKE_Fortran_FLAGS "-O3 -cpp -DGNU -fallow-argument-mismatch -std=gnu")

# Only release builds target the CPU they are built on: a debug or sanitizer
# build may run on another machine, like a CI runner restoring a cached build.
set(CMAKE_C_FLAGS_RELEASE "-O3 -DNDEBUG -march=native")
set(CMAKE_Fortran_FLAGS_RELEASE "-O3 -DNDEBUG -march=native")

set(CUQDYN_MPI OFF)

set(MISQP_LIBRARY_DIR "${PROJECT_SOURCE_DIR}/deps/misqp/gnu")
set(LIBRARIES "")
