# Used for every C and C++ library built from source on Windows (see .cargo/config.toml).
#
# Rust links the C++ runtime statically here, so the libraries must too: CMake's default is the DLL version, and the
# two do not link together.
set(CMAKE_MSVC_RUNTIME_LIBRARY "MultiThreaded")
