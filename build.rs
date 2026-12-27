use winresource::WindowsResource;

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").unwrap() == "windows" {
        let mut res = WindowsResource::new();

        // Version aus Cargo.toml wird automatisch übernommen
        res.set("ProductName", "TermOLine");
        res.set("FileDescription", "A simple serial terminal monitor with HEX and automatic reconnet.");
        res.set("LegalCopyright", "Copyright © 2026 Alexander Predl, All rights reserved.");

        // Icon einbetten
        res.set_icon("images/icon.ico");

        res.compile().expect("Failed to compile Windows resources");
    }
}
