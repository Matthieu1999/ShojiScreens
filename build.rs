fn main() {
    // Strings carry no translation context, so one .po entry serves every component.
    let config = slint_build::CompilerConfiguration::new()
        .with_style("fluent".into())
        .with_bundled_translations("translations")
        .with_default_translation_context(slint_build::DefaultTranslationContext::None);
    slint_build::compile_with_config("ui/settings.slint", config)
        .expect("the settings UI compiles");

    // The icon that Explorer, the taskbar and the Start menu show, and the name Task Manager shows.
    let mut resources = winresource::WindowsResource::new();
    resources
        .set_icon("assets/shojiscreens.ico")
        .set("FileDescription", "ShojiScreens")
        .set("ProductName", "ShojiScreens")
        .set("LegalCopyright", "MIT License");
    resources.compile().expect("the Windows resources compile");
}
