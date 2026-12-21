//! Adapt asynchronous host submissions to synchronous guest calls on the VM thread.
use crate::{
    status::{BROWSER, ENVIRONMENT, HTTP, MEDIA, SOCKET},
    AdapterFailure, HostCapabilities, TransportFailure,
};
use dexvm::vm::scheduler::{Reply, Submission, Suspend};
use std::{
    sync::{Arc, Mutex},
    task::Waker,
    time::{Duration, Instant},
};

struct Slot<T> {
    value: Option<T>,
    wake: Option<Waker>,
}

#[derive(Clone)]
struct Scheduler {
    suspend: Suspend,
    cancelled: Option<crate::Cancellation>,
    deadline: Option<Arc<std::sync::OnceLock<Instant>>>,
}

impl Scheduler {
    fn check(&self, limit: Instant) -> Result<(), TransportFailure> {
        if self.cancelled.as_ref().is_some_and(|check| check()) {
            return Err(TransportFailure::Cancelled);
        }
        let now = Instant::now();
        if now >= limit
            || self
                .deadline
                .as_ref()
                .and_then(|d| d.get())
                .is_some_and(|d| now >= *d)
        {
            return Err(TransportFailure::Deadline);
        }
        Ok(())
    }

    fn exchange<T: Send + 'static>(
        &self,
        start: impl FnOnce(Box<dyn FnOnce(T) + Send>),
    ) -> Result<T, TransportFailure> {
        let deadline = Instant::now() + Duration::from_secs(60);
        self.check(deadline)?;
        let slot = Arc::new(Mutex::new(Slot {
            value: None,
            wake: None,
        }));
        let weak = Arc::downgrade(&slot);
        start(Box::new(move |value| {
            if let Some(slot) = weak.upgrade() {
                let wake = {
                    let mut slot = slot.lock().unwrap();
                    slot.value = Some(value);
                    slot.wake.take()
                };
                if let Some(w) = wake {
                    w.wake()
                }
            }
        }));
        loop {
            self.check(deadline)?;
            if let Some(v) = slot.lock().unwrap().value.take() {
                return Ok(v);
            }
            let mut ready = std::pin::pin!(std::future::poll_fn(|cx| {
                let mut slot = slot.lock().unwrap();
                if slot.value.is_some() {
                    std::task::Poll::Ready(())
                } else {
                    slot.wake = Some(cx.waker().clone());
                    std::task::Poll::Pending
                }
            }));
            (self.suspend)(
                ready.as_mut(),
                Some(
                    deadline
                        .saturating_duration_since(Instant::now())
                        .min(Duration::from_millis(50)),
                ),
            );
        }
    }
}

/// Bind only advertised capabilities. The host owns the media callback's encoding.
pub fn install_scheduled(
    host: &mut HostCapabilities,
    services: u32,
    media: impl Fn(&[u8], Box<dyn FnOnce(Option<u16>) + Send>) + Send + Sync + 'static,
) -> Result<(), AdapterFailure> {
    let send = host.submit.clone().ok_or("missing scheduler submitter")?;
    let scheduler = Scheduler {
        suspend: host
            .suspend
            .clone()
            .ok_or("missing scheduler suspension hook")?,
        cancelled: host.cancelled.clone(),
        deadline: host.transport_deadline.clone(),
    };
    if services & HTTP != 0 {
        let http = send.clone();
        let scheduler = scheduler.clone();
        host.http = Some(Arc::new(move |request| {
            match scheduler.exchange(|done| http(Submission::Http(request), done)) {
                Ok(Reply::Http(reply)) => reply,
                Ok(_) => Err(TransportFailure::InvalidReply),
                Err(reason) => Err(reason),
            }
        }));
    }
    let commands = scheduler.clone();
    let command: crate::CommandTransport = Arc::new(move |request| {
        match commands.exchange(|done| send(Submission::Command(request), done)) {
            Ok(Reply::Command(reply)) => reply,
            Ok(_) => Err(TransportFailure::InvalidReply.message().into()),
            Err(reason) => Err(reason.message().into()),
        }
    });
    if services & BROWSER != 0 {
        host.browser = Some(command.clone());
    }
    if services & SOCKET != 0 {
        host.websocket = Some(command.clone());
    }
    if services & ENVIRONMENT != 0 {
        host.environment = Some(command.clone());
    }
    if services & MEDIA != 0 {
        host.guest_media = Some(Arc::new(move |frame| {
            scheduler
                .exchange(|tx| {
                    media(frame, tx);
                })
                .ok()
                .flatten()
        }));
    }

    Ok(())
}
