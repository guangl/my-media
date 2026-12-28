//! Compile the production templates for direct PostgreSQL integration tests.
use std::io::{self, Read};

#[path = "../src/infrastructure/db/condition.rs"]
mod condition;
#[path = "../src/infrastructure/db/projection.rs"]
mod projection;
#[path = "../src/infrastructure/db/subtitle_filters.rs"]
mod subtitle_filters;

fn main() {
    let mut template = String::new();
    io::stdin().read_to_string(&mut template).unwrap();
    print!(
        "{}",
        projection::render(&subtitle_filters::render(&template))
    );
}
