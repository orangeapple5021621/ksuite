//! What answers in the network or over the air, each as soon as it does. Windows itself only gives up after half a minute.

use super::Page;
use crate::worker;
use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use windows::core::*;
use windows::Devices::Enumeration::*;
use windows::Foundation::{IPropertyValue, TypedEventHandler};

pub struct Question {
    pub which: String,
    /// What is to be known about each.
    pub wanted: &'static [&'static str],
    pub kind: DeviceInformationKind,
}

pub enum Search<T> {
    Quiet,
    Looking(Vec<T>),
    Found(Vec<T>),
    /// The name of one, and what is happening with it.
    Busy(String, String),
}

/// What a group of the Devices page has found so far.
pub struct Finder<T>(Mutex<Search<T>>);

impl<T: Send + 'static> Finder<T> {
    pub const fn new() -> Self {
        Self(Mutex::new(Search::Quiet))
    }

    pub fn search(&self) -> MutexGuard<'_, Search<T>> {
        self.0.lock().unwrap()
    }

    pub fn set(&self, search: Search<T>) {
        *self.search() = search;
        worker::load(Page::Devices);
    }

    pub fn busy(&self, name: &str, what: &str) {
        self.set(Search::Busy(name.into(), what.into()));
    }

    /// `note` puts one into the list, and says whether that has changed it.
    pub fn look(&'static self, questions: Vec<Question>, read: fn(&DeviceInformation) -> Option<T>, note: fn(&mut Vec<T>, T) -> bool) {
        *self.search() = Search::Looking(Vec::new());
        std::thread::spawn(move || {
            worker::prepare();
            for one in Nearby::new(&questions).filter_map(|one| read(&one)) {
                let is_new = match &mut *self.search() {
                    Search::Looking(found) => note(found, one),
                    // Once somebody has chosen one, the rest does not matter.
                    _ => return,
                };
                if is_new {
                    worker::load(Page::Devices);
                }
            }
            let mut search = self.search();
            if let Search::Looking(found) = &mut *search {
                *search = Search::Found(std::mem::take(found));
            }
            drop(search);
            worker::load(Page::Devices);
        });
    }
}

/// Goes over the answers. One comes again when more is known about it.
pub struct Nearby {
    watchers: Vec<DeviceWatcher>,
    told: Receiver<Option<DeviceInformation>>,
    /// How many of them are still looking.
    looking: usize,
}

impl Nearby {
    pub fn new(questions: &[Question]) -> Self {
        let (tell, told) = channel();
        let watchers: Vec<_> = questions.iter().filter_map(|question| watch(question, tell.clone()).ok()).collect();
        Self { looking: watchers.len(), watchers, told }
    }
}

impl Iterator for Nearby {
    type Item = DeviceInformation;

    fn next(&mut self) -> Option<DeviceInformation> {
        while self.looking > 0 {
            match self.told.recv().ok()? {
                Some(one) => return Some(one),
                None => self.looking -= 1,
            }
        }
        None
    }
}

impl Drop for Nearby {
    fn drop(&mut self) {
        // Windows finishes its round before it stops, and nobody is to wait for that.
        let watchers = std::mem::take(&mut self.watchers);
        std::thread::spawn(move || watchers.iter().for_each(|watcher| _ = watcher.Stop()));
    }
}

fn watch(question: &Question, tell: Sender<Option<DeviceInformation>>) -> Result<DeviceWatcher> {
    let wanted = (!question.wanted.is_empty()).then(|| windows_collections::IIterable::from(question.wanted.iter().map(|name| HSTRING::from(*name)).collect::<Vec<_>>()));
    let watcher = DeviceInformation::CreateWatcherWithKindAqsFilterAndAdditionalProperties(&HSTRING::from(&question.which), wanted.as_ref(), question.kind)?;
    let known: Arc<Mutex<HashMap<HSTRING, DeviceInformation>>> = Arc::default();
    let (before, more, done) = (known.clone(), tell.clone(), tell.clone());
    watcher.Added(&TypedEventHandler::new(move |_, one: Ref<DeviceInformation>| {
        let one = one.ok()?;
        known.lock().unwrap().insert(one.Id()?, one.clone());
        let _ = tell.send(Some(one.clone()));
        Ok(())
    }))?;
    // Who does not listen to this is told of everything at the end only.
    watcher.Updated(&TypedEventHandler::new(move |_, news: Ref<DeviceInformationUpdate>| {
        let news = news.ok()?;
        if let Some(one) = before.lock().unwrap().get(&news.Id()?) {
            one.Update(news)?;
            let _ = more.send(Some(one.clone()));
        }
        Ok(())
    }))?;
    watcher.EnumerationCompleted(&TypedEventHandler::new(move |_, _| {
        let _ = done.send(None);
        Ok(())
    }))?;
    watcher.Start()?;
    Ok(watcher)
}

pub fn words(one: &DeviceInformation, name: &str) -> Vec<String> {
    let mut words = Array::new();
    let value = one.Properties().and_then(|about| about.Lookup(&HSTRING::from(name))).and_then(|value| value.cast::<IPropertyValue>());
    let _ = value.and_then(|value| value.GetStringArray(&mut words));
    words.iter().map(HSTRING::to_string).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Devices::Bluetooth::{BluetoothDevice, BluetoothLEDevice};

    /// Without Bluetooth nobody answers, but Windows has to understand the question.
    #[test]
    fn a_question_about_bluetooth_comes_to_an_end() {
        worker::prepare();
        let which = [BluetoothDevice::GetDeviceSelectorFromPairingState(true), BluetoothLEDevice::GetDeviceSelectorFromPairingState(true)];
        let questions: Vec<_> = which.into_iter().flatten().map(|which| Question { which: which.to_string(), wanted: &[], kind: DeviceInformationKind::AssociationEndpoint }).collect();
        let nearby = Nearby::new(&questions);
        assert_eq!(nearby.looking, 2);
        nearby.for_each(|one| drop(one.Name().unwrap()));
    }
}
