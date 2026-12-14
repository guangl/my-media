use std::time::{SystemTime, UNIX_EPOCH};

fn main() {
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rerun-if-changed=../migrations");
    println!("cargo:rerun-if-env-changed=SOURCE_DATE_EPOCH");
    let built = std::env::var("SOURCE_DATE_EPOCH")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or_else(|| {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_secs()
        });
    println!("cargo:rustc-env=MYMEDIA_BUILD_EPOCH={built}");
    let path = "../../contracts/system.bin";
    println!("cargo:rerun-if-changed={path}");
    connectrpc_build::Config::new()
        .files(&["mymedia/v1/system.proto"])
        .descriptor_set(path)
        .generate_json(true)
        .include_file("_connectrpc.rs")
        .compile()
        .expect("generate Rust Connect service");
}
