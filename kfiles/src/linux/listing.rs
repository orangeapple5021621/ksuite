//! Nobody keeps a list of open folders here. Programs that want to show one ask `service` instead.

use crate::native::shell::Address;
use kit::Win;
use std::cell::RefCell;
use std::io::{ErrorKind, Result};
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// Files other programs want to have pointed out.
pub type Wishes = Rc<RefCell<Vec<PathBuf>>>;

pub enum Listing {}

impl Listing {
    pub fn new(_: Win, _: &Path, _: Option<Address>, _: u32, _: Wishes) -> Result<Self> {
        Err(ErrorKind::Unsupported.into())
    }

    pub fn moved_to(&self, _: &Path) {}
}
