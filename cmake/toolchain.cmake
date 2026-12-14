# Settings for every C and C++ library built from source (.cargo/config.toml points CMake here).

# Windows: Rust links the C++ runtime statically, so the libraries must too. CMake's default is the DLL version, and
# the two do not link together.
set(CMAKE_MSVC_RUNTIME_LIBRARY "MultiThreaded")

# PROJ and GDAL use only the data files built into the program. Otherwise they first look in places we do not control: a
# PROJ_DATA variable set by another GIS program, the folders of the machine that built the program, and the current one.
# The cost is that PROJ cannot read other datum grids from disk either.
set(USE_ONLY_EMBEDDED_RESOURCE_FILES ON CACHE BOOL "" FORCE)
set(EMBED_PROJ_DATA_PATH OFF CACHE BOOL "" FORCE)
