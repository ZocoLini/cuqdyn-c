set(CMAKE_C_COMPILER mpicc)
set(CMAKE_CXX_COMPILER mpic++)
set(CMAKE_Fortran_COMPILER mpifort)
set(CMAKE_C_FLAGS "-O3 -DGNU -fPIC -no-pie -w")
set(CMAKE_Fortran_FLAGS
    "-O3 -cpp -DGNU -w -fallow-argument-mismatch -std=gnu -DGNU"
)

# Only release builds target the CPU they are built on: a debug or sanitizer
# build may run on another machine, like a CI runner restoring a cached build.
set(CMAKE_C_FLAGS_RELEASE "-O3 -DNDEBUG -march=native")
set(CMAKE_Fortran_FLAGS_RELEASE "-O3 -DNDEBUG -march=native")

set(CUQDYN_MPI ON)

set(MISQP_LIBRARY_DIR "${CMAKE_CURRENT_SOURCE_DIR}/deps/misqp/gnu")
set(LIBRARIES mpi)
