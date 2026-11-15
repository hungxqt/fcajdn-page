//! Tier 1 Feature Coverage Tests (135 tests total across 27 features, 5 tests each).
//!
//! Organized into 5 test suites:
//! 1. `f01_to_f07_db_schema`: Features 1 to 7 (35 tests)
//! 2. `f08_to_f14_domain_auth`: Features 8 to 14 (35 tests)
//! 3. `f15_to_f19_storage`: Features 15 to 19 (25 tests)
//! 4. `f20_to_f23_api_frontend`: Features 20 to 23 (20 tests)
//! 5. `f24_to_f27_reliability`: Features 24 to 27 (20 tests)

pub mod f01_to_f07_db_schema;
pub mod f08_to_f14_domain_auth;
pub mod f15_to_f19_storage;
pub mod f20_to_f23_api_frontend;
pub mod f24_to_f27_reliability;
