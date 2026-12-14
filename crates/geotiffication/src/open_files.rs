//! How many files the program may have open at once. Merging keeps all of its sources open.

/// Linux and macOS start programs with a low limit, often 1024 or 256, and let them raise it to another one. Windows has
/// none that matters here.
#[cfg(unix)]
pub fn allow_many() {
    const ENOUGH: libc::rlim_t = 65_536;

    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: both calls only use the struct that they are given. If one fails, the limit stays as it was.
    unsafe {
        if libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) == 0 && limit.rlim_cur < ENOUGH {
            // macOS refuses more than its own limit for one program, which the highest of them can exceed.
            for wanted in [ENOUGH, 10_240] {
                limit.rlim_cur = wanted.min(limit.rlim_max);
                if libc::setrlimit(libc::RLIMIT_NOFILE, &limit) == 0 {
                    break;
                }
            }
        }
    }
}

#[cfg(not(unix))]
pub fn allow_many() {}
