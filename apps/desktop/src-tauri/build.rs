fn main() {
    // `pnpm install:app` passes the commit it builds from, shown in the footer.
    println!("cargo:rerun-if-env-changed=MERGETRAY_BUILD_COMMIT");
    println!("cargo:rerun-if-env-changed=MERGETRAY_PLAUSIBLE_SITE");
    tauri_build::build();
}
