//! IP addresses and networks, read by DuckDB's `inet` extension. `CAST(x AS INET)` takes an
//! IPv4 or IPv6 address, or a network in CIDR notation (`10.0.0.0/8`); `ip <<= network`
//! tests containment.

/// IP functions allowed in calculated fields and dataset queries, by DuckDB's lowercase
/// name. They read only their arguments.
pub const IP_FUNCTIONS: &[&str] = &["host", "family", "network", "broadcast", "netmask"];
