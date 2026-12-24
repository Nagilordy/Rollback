//! Gives Rollback.exe its icon and version details.
fn main() {
    println!("cargo:rerun-if-changed=../packaging/app_icon.ico");
    #[cfg(windows)]
    {
        let mut r = winresource::WindowsResource::new();
        r.set_icon("../packaging/app_icon.ico").set("ProductName", "Rollback").set("FileDescription", "Rollback");
        r.compile().expect("the icon goes in");
    }
}
