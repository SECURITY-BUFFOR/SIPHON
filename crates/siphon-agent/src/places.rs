//! Places for connections. When all are taken, connections on which nobody asks for anything make
//! room, the one that was quiet for longest first. Browsers keep theirs for minutes and open a new
//! one when they need it; whoever only wants to take all places cannot keep them.

use std::collections::{BTreeMap, HashMap};
use std::net::IpAddr;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

use crate::strangers;

struct Connection {
    from: IpAddr,
    /// How many people with a link are getting an answer on it.
    answers: usize,
    /// Its place in `quiet`, as long as there are none.
    quiet: u64,
    leave: CancellationToken,
}

#[derive(Default)]
struct Taken {
    connections: HashMap<u64, Connection>,
    /// The connections that can make room, in this order.
    quiet: BTreeMap<u64, u64>,
    /// How many each address has, or each IPv6 network.
    sources: HashMap<IpAddr, usize>,
    /// The last number that was given to anything here.
    last: u64,
}

impl Taken {
    fn next(&mut self) -> u64 {
        self.last += 1;
        self.last
    }

    fn remove(&mut self, id: u64) {
        let Some(gone) = self.connections.remove(&id) else {
            return;
        };
        self.quiet.remove(&gone.quiet);
        if let Some(count) = self.sources.get_mut(&gone.from) {
            *count -= 1;
            if *count == 0 {
                self.sources.remove(&gone.from);
            }
        }
        gone.leave.cancel();
    }

    /// Sends a quiet connection away, if there is one; only one from there if `from` says so.
    fn make_room(&mut self, from: Option<IpAddr>) -> bool {
        let fits = |id: &u64| {
            let connection = self.connections.get(id);
            connection.is_some_and(|c| from.is_none_or(|from| c.from == from))
        };
        let Some(id) = self.quiet.values().copied().find(fits) else {
            return false;
        };
        self.remove(id);
        true
    }
}

pub struct Places {
    most: usize,
    taken: Mutex<Taken>,
    /// Rings when a connection has ended or can make room.
    freed: Notify,
}

impl Places {
    pub fn new(most: usize) -> Self {
        Self {
            most,
            taken: Mutex::default(),
            freed: Notify::new(),
        }
    }

    fn taken(&self) -> MutexGuard<'_, Taken> {
        self.taken.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Returns when there is a place for one more.
    pub async fn room(&self) {
        loop {
            let freed = self.freed.notified();
            {
                let mut taken = self.taken();
                if taken.connections.len() < self.most || taken.make_room(None) {
                    return;
                }
            }
            freed.await;
        }
    }

    /// `None` when people at this address are using half of all places already, so there is always
    /// room for others.
    pub fn take(self: &Arc<Self>, from: IpAddr) -> Option<Seat> {
        let from = strangers::source(from);
        let share = (self.most / 2).max(1);
        let mut taken = self.taken();
        let has = taken.sources.get(&from).copied().unwrap_or_default();
        if has >= share && !taken.make_room(Some(from)) {
            return None;
        }
        let (id, quiet, leave) = (taken.next(), taken.next(), CancellationToken::new());
        *taken.sources.entry(from).or_default() += 1;
        taken.quiet.insert(quiet, id);
        let connection = Connection {
            from,
            answers: 0,
            quiet,
            leave: leave.clone(),
        };
        taken.connections.insert(id, connection);
        Some(Seat {
            id,
            places: self.clone(),
            leave,
        })
    }
}

/// The place of one connection, free again when this is dropped.
pub struct Seat {
    id: u64,
    places: Arc<Places>,
    leave: CancellationToken,
}

impl Seat {
    /// Returns when somebody else needs the place, and has it already.
    pub async fn given_away(&self) {
        self.leave.cancelled().await;
    }

    /// Keeps the place until the answer to somebody with a link is on its way.
    pub fn answering(self: &Arc<Self>) -> Answering {
        let taken = &mut *self.places.taken();
        if let Some(connection) = taken.connections.get_mut(&self.id) {
            connection.answers += 1;
            taken.quiet.remove(&connection.quiet);
        }
        Answering(self.clone())
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        self.places.taken().remove(self.id);
        self.places.freed.notify_waiters();
    }
}

pub struct Answering(Arc<Seat>);

impl Drop for Answering {
    fn drop(&mut self) {
        let (id, places) = (self.0.id, &self.0.places);
        let taken = &mut *places.taken();
        let quiet = taken.next();
        if let Some(connection) = taken.connections.get_mut(&id) {
            connection.answers -= 1;
            if connection.answers == 0 {
                connection.quiet = quiet;
                taken.quiet.insert(quiet, id);
                places.freed.notify_waiters();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::time::timeout;

    use super::*;

    fn take(places: &Arc<Places>, last: u8) -> Option<Arc<Seat>> {
        places.take(IpAddr::from([192, 0, 2, last])).map(Arc::new)
    }

    fn has_to_go(seat: &Arc<Seat>) -> bool {
        seat.leave.is_cancelled()
    }

    async fn has_room(places: &Places) -> bool {
        let room = timeout(Duration::from_millis(20), places.room());
        room.await.is_ok()
    }

    #[tokio::test]
    async fn the_longest_quiet_one_makes_room() {
        let places = Arc::new(Places::new(4));
        let all = [1, 2, 3, 4].map(|n| take(&places, n).unwrap());
        // Two answers at once on the first, one is done; the second was quiet for a moment only.
        let first = all[0].answering();
        drop(all[0].answering());
        drop(all[1].answering());
        assert!(has_room(&places).await);
        assert_eq!(all.each_ref().map(has_to_go), [false, false, true, false]);
        let fifth = take(&places, 5).unwrap();
        let busy = [&all[1], &all[3], &fifth].map(Seat::answering);
        assert!(!has_room(&places).await);
        // As soon as somebody is finished, it goes on.
        let waits = tokio::spawn({
            let places = places.clone();
            async move { places.room().await }
        });
        tokio::task::yield_now().await;
        drop(first);
        timeout(Duration::from_secs(5), waits)
            .await
            .unwrap()
            .unwrap();
        assert!(has_to_go(&all[0]) && !has_to_go(&all[1]));
        drop((busy, all, fifth));
        let taken = places.taken();
        assert!(taken.connections.is_empty() && taken.quiet.is_empty() && taken.sources.is_empty());
    }

    #[tokio::test]
    async fn an_address_has_half_of_them() {
        let places = Arc::new(Places::new(4));
        let (other, busy) = (take(&places, 2).unwrap(), take(&places, 1).unwrap());
        let answering = busy.answering();
        let quiet = take(&places, 1).unwrap();
        // It makes room for itself, not at the cost of others.
        let next = take(&places, 1).unwrap();
        assert!(has_to_go(&quiet) && !has_to_go(&other));
        // Ending later changes nothing any more.
        drop(quiet);
        let also = next.answering();
        assert!(take(&places, 1).is_none());
        assert!(take(&places, 3).is_some());
        drop((answering, also));
        assert!(take(&places, 1).is_some());
    }
}
