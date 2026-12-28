#[cfg(not(feature = "compat"))]
fn main() {}
#[cfg(feature = "compat")]
fn main() {
    println!("cargo:rerun-if-changed=../subscriptions/src/rpc.bin");
    connectrpc_build::Config::new()
        .files(&["rpc.proto"])
        .descriptor_set("../subscriptions/src/rpc.bin")
        .generate_json(true)
        .include_file("_connectrpc.rs")
        .compile()
        .expect("generate service bindings");
}
