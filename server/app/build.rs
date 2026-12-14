fn main() {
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
