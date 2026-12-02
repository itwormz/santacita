//! Connect a live browser visit to an off-thread, cancellable Telegram ballot.
use ceh_browser::session_driver::{DriverUpdate, OfficeOffer};
use ceh_services::notifications::office_choice::OfficeChannel;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver},
};

pub(crate) struct OfficeSelection {
    channel: Option<Arc<OfficeChannel>>,
    language: String,
    profile: String,
    offer: Option<ActiveOffer>,
}

struct ActiveOffer {
    source: OfficeOffer,
    live: Arc<AtomicBool>,
    choice: Receiver<usize>,
}
impl Drop for ActiveOffer {
    fn drop(&mut self) {
        self.live.store(false, Ordering::Release);
    }
}

impl OfficeSelection {
    pub(crate) fn new(
        channel: Option<Arc<OfficeChannel>>,
        profile: String,
        language: String,
    ) -> Self {
        Self {
            channel,
            language,
            profile,
            offer: None,
        }
    }

    pub(crate) fn clear(&mut self) {
        self.offer = None;
    }

    pub(crate) fn observe(&mut self, update: &DriverUpdate) -> Option<(OfficeOffer, usize)> {
        let channel = self.channel.as_ref()?;
        let source = OfficeOffer::from_update(update);
        if let Some(active) = &self.offer
            && source.as_ref() == Some(&active.source)
        {
            return active
                .choice
                .try_recv()
                .ok()
                .map(|index| (active.source.clone(), index));
        }
        self.offer = None;
        let source = source?;
        let ballot = source.clone();
        let live = Arc::new(AtomicBool::new(true));
        let current = Arc::clone(&live);
        let channel = Arc::clone(channel);
        let language = self.language.clone();
        let profile = self.profile.clone();
        let (sender, choice) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("ceh-telegram-office".into())
            .spawn(move || {
                let Ok(http) = ceh_services::notifications::HttpDelivery::new() else {
                    return;
                };
                channel.offer(
                    &http,
                    ballot.labels(),
                    &profile,
                    &language,
                    || current.load(Ordering::Acquire),
                    |index| sender.try_send(index).is_ok(),
                );
            })
            .ok()?;
        self.offer = Some(ActiveOffer {
            source,
            live,
            choice,
        });
        None
    }
}
