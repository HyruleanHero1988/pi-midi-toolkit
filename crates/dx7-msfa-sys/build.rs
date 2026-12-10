fn main() {
    let amalg = "c_dx7/dx7_amalg.c";
    println!("cargo:rerun-if-changed={amalg}");
    println!("cargo:rerun-if-changed=c_dx7/dx7_api.h");
    println!("cargo:rerun-if-changed=c_dx7/dx7_core.c");
    println!("cargo:rerun-if-changed=c_dx7/dx7_tables.h");
    println!("cargo:rerun-if-changed=c_dx7/sine_q15.h");
    println!("cargo:rerun-if-changed=c_dx7/dx7_factory.h");
    cc::Build::new()
        .file(amalg)
        .include("c_dx7")
        .warnings(false)
        .compile("pidi_dx7");
}
