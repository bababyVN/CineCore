mod commands;
mod studio_ui;
mod studio_wizard;

fn main() -> anyhow::Result<()> {
    commands::run()
}
