use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let protoc = protoc_bin_vendored::protoc_bin_path()?;
    std::env::set_var("PROTOC", protoc);

    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR")?);
    let proto_root = manifest_dir.join("../../../proto");
    let ipc_proto = proto_root.join("ipc/adapter_ipc.proto");
    println!("cargo:rerun-if-changed={}", ipc_proto.display());

    prost_build::Config::new().compile_protos(&[&ipc_proto], &[&proto_root])?;
    Ok(())
}
