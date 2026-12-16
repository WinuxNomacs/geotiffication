//! The terms under which this software and everything inside it is given away. Each way to ship it has to carry them.

/// The licences of geotiffy, then the notices of all that is built in. `cargo xtask notices` writes the latter.
pub const LICENCES: &str = concat!(
    "geotiffy is licensed under either of the following two, at your option.\nThe notices of others follow below them.\n\n",
    include_str!("../../../LICENSE-MIT"),
    "\n",
    include_str!("../../../LICENSE-APACHE"),
    "\n",
    include_str!("../../../THIRD-PARTY.txt"),
);
