/// The mouse over the title's window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pointer {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub buttons: [bool; 3],
    pub side: [bool; 2],
    /// The pointer is on the window's screen (`x` and `y` mean nothing otherwise).
    pub same_screen: bool,
}
