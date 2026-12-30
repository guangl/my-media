fn main() {
    println!("cargo:rerun-if-changed=src/rpc.bin");
    connectrpc_build::Config::new()
        .files(&["rpc.proto"])
        .descriptor_set("src/rpc.bin")
        .generate_json(true)
        .include_file("_connectrpc.rs")
        .compile()
        .expect("generate service bindings");
}
