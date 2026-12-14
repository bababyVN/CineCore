mod commands;
mod studio_ui;

fn main() -> anyhow::Result<()> {
    commands::run()
}
