fn main() {
    let amalg = "c_fm6/fm6_amalg.c";
    println!("cargo:rerun-if-changed={amalg}");
    println!("cargo:rerun-if-changed=c_fm6/fm6_api.h");
    println!("cargo:rerun-if-changed=c_fm6/fm6_core.c");
    println!("cargo:rerun-if-changed=c_fm6/fm6_tables.h");
    println!("cargo:rerun-if-changed=c_fm6/sine_q15.h");
    println!("cargo:rerun-if-changed=c_fm6/felucca_fm6.h");
    cc::Build::new()
        .file(amalg)
        .include("c_fm6")
        .warnings(false)
        .compile("clipper_fm6");
}
