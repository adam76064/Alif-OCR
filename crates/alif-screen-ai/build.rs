fn main() {
    // On Linux, Chrome's library looks for a few functions in the program that loads it. See src/main.rs.
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "linux") {
        println!("cargo:rustc-link-arg-bins=-rdynamic");
    }
}
