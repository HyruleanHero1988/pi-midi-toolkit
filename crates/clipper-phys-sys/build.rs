fn main() {
    let phys = "c_phys/phys_amalg.c";
    println!("cargo:rerun-if-changed={phys}");
    println!("cargo:rerun-if-changed=c_phys/phys_api.h");
    cc::Build::new()
        .file(phys)
        .include("c_phys")
        .warnings(false)
        .compile("clipper_phys");
}
