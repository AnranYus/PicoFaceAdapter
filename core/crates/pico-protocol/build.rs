use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let protoc = protoc_bin_vendored::protoc_bin_path()?;
    std::env::set_var("PROTOC", protoc);

    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR")?);
    let proto_root = manifest_dir.join("../../../docs/proto");

    let protos = [
        proto_root.join("ps_rpc/common.proto"),
        proto_root.join("ps_rpc/request_base.proto"),
        proto_root.join("ps_rpc/client.proto"),
        proto_root.join("ps_rpc/event/event.proto"),
        proto_root.join("ps_rpc/streaming/common.proto"),
        proto_root.join("ps_rpc/streaming/eye_tracking.proto"),
        proto_root.join("ps_rpc/streaming/face_tracking.proto"),
    ];

    for p in &protos {
        println!("cargo:rerun-if-changed={}", p.display());
    }

    prost_build::Config::new().compile_protos(&protos, &[&proto_root])?;
    Ok(())
}
