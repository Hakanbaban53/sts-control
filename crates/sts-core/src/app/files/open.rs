//! Computers and browsers: nothing to ask, the system lets a program see the files of its user.

pub fn allowed() -> bool {
    true
}

pub fn ask() -> std::io::Result<()> {
    Ok(())
}
