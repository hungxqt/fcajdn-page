//! Tier 2 Boundary, Edge, and Corner Case Tests (135 tests total across 27 features, 5 tests each).
//!
//! Organized into 5 test suites:
//! 1. `b01_to_b07_db_schema`: Features 1 to 7 (35 tests)
//! 2. `b08_to_b14_domain_auth`: Features 8 to 14 (35 tests)
//! 3. `b15_to_b19_storage`: Features 15 to 19 (25 tests)
//! 4. `b20_to_b23_api_frontend`: Features 20 to 23 (20 tests)
//! 5. `b24_to_b27_reliability`: Features 24 to 27 (20 tests)

pub mod b01_to_b07_db_schema;
pub mod b08_to_b14_domain_auth;
pub mod b15_to_b19_storage;
pub mod b20_to_b23_api_frontend;
pub mod b24_to_b27_reliability;
