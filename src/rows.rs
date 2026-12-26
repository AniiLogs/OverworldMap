//! What a look at the game's list of what was just picked up has in it: the bars of its rows, and where they stand. (Only
//! what loot.rs needs of it: the reading of the pictures takes this file's place.)

/// Where the middle of a row can stand, in units from the top of the picture (2700 of them): 0 to 4 the list's own places,
/// 5 to 7 those it has while a card for using a thing at once pushes it down, 8 while two cards do.
pub const PLACES: [f64; 9] = [1544.0, 1680.0, 1816.0, 1952.0, 2088.0, 1864.0, 2000.0, 2136.0, 2074.0];

/// A row's bar as a picture has it: which of PLACES it stands at, and the quality its colour stands for (1 grey, 2 green,
/// 3 blue, 4 purple, 5 gold, 6 rainbow).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bar {
    pub place: u8,
    pub quality: u8,
}
