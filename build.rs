fn main() -> std::io::Result<()> {
    println!("cargo:rerun-if-changed=assets/sleepless.ico");
    winresource::WindowsResource::new().set_icon("assets/sleepless.ico").compile()
}
