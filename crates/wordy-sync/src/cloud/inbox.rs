//! What a room has delivered, kept until it is part of the saved project.
//! The cursor in `cloud.json` decides what the room sends again after a
//! restart, so it never passes an update that is not on disk here.

type Update = (u64, Vec<u8>);

#[derive(Debug, Default)]
pub struct Inbox {
    /// Highest sequence number the room has delivered or acked to us.
    delivered: u64,
    /// Delivered but not tried yet.
    waiting: Vec<Update>,
    /// Could not be applied; tried again whenever something new arrives.
    held: Vec<Update>,
    /// Applied in memory, but the project has not been saved since.
    unsaved: bool,
}

impl Inbox {
    pub fn new(last_seq: u64) -> Self {
        Self {
            delivered: last_seq,
            ..Self::default()
        }
    }

    pub fn receive(&mut self, batch: Vec<Update>) {
        if let Some((seq, _)) = batch.last() {
            self.reached(*seq);
        }
        self.waiting.extend(batch);
    }

    pub fn reached(&mut self, seq: u64) {
        self.delivered = self.delivered.max(seq);
    }

    /// The room was recreated and counts from the start again.
    pub fn restart(&mut self) {
        self.delivered = 0;
    }

    pub fn delivered(&self) -> u64 {
        self.delivered
    }

    pub fn has_waiting(&self) -> bool {
        !self.waiting.is_empty()
    }

    /// Hand every update that still has to land to `apply`, which returns
    /// the positions it could not apply and whether the project changed. That
    /// is not the same as none failing: most of a replay is already here, and
    /// part of an update can land without the rest. Returns whether it changed.
    pub fn apply(&mut self, apply: impl FnOnce(&[Vec<u8>]) -> (Vec<usize>, bool)) -> bool {
        let mut updates = std::mem::take(&mut self.held);
        updates.append(&mut self.waiting);
        updates.sort();
        updates.dedup();
        let (seqs, bytes): (Vec<u64>, Vec<Vec<u8>>) = updates.into_iter().unzip();
        let (failed, changed) = apply(&bytes);
        self.held = seqs
            .into_iter()
            .zip(bytes)
            .enumerate()
            .filter(|(i, _)| failed.contains(i))
            .map(|(_, update)| update)
            .collect();
        self.unsaved |= changed;
        changed
    }

    /// The project was saved with everything applied so far.
    pub fn saved(&mut self) {
        self.unsaved = false;
    }

    /// Some updates failed. Each was tried until nothing more would land, and
    /// the room sends an edit after those it builds on, so waiting won't help.
    pub fn stuck(&self) -> bool {
        !self.held.is_empty()
    }

    /// Everything delivered is in the saved project.
    pub fn settled(&self) -> bool {
        self.waiting.is_empty() && self.held.is_empty() && !self.unsaved
    }

    /// The sequence number the room may count as received here, or `None`
    /// while applied updates are not saved and the old one has to stand.
    pub fn cursor(&self) -> Option<u64> {
        if self.unsaved {
            return None;
        }
        let first_missing = self.waiting.iter().chain(&self.held).map(|(seq, _)| *seq).min();
        Some(match first_missing {
            Some(seq) => self.delivered.min(seq.saturating_sub(1)),
            None => self.delivered,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn update(seq: u64) -> Update {
        (seq, vec![seq as u8])
    }

    #[test]
    fn nothing_counts_as_received_before_it_is_saved() {
        let mut inbox = Inbox::new(4);
        inbox.receive(vec![update(5), update(6)]);
        assert_eq!(inbox.cursor(), Some(4), "delivered but not applied");
        assert!(inbox.apply(|_| (vec![], true)));
        assert_eq!(inbox.cursor(), None, "applied but not saved");
        assert!(!inbox.settled());
        inbox.reached(7);
        assert_eq!(inbox.cursor(), None, "an ack for our own edit changes nothing");
        inbox.saved();
        assert_eq!(inbox.cursor(), Some(7));
        assert!(inbox.settled());
    }

    #[test]
    fn a_bad_update_is_kept_and_the_others_land() {
        let mut inbox = Inbox::new(0);
        inbox.receive(vec![update(1), update(2), update(3)]);
        assert!(inbox.apply(|_| (vec![1], true)));
        inbox.saved();
        assert_eq!(inbox.cursor(), Some(1), "stops just before the bad one");
        assert!(!inbox.has_waiting(), "nothing asks for another try by itself");
        assert!(!inbox.settled());
        assert!(inbox.stuck());

        inbox.receive(vec![update(4)]);
        inbox.apply(|updates| {
            assert_eq!(updates, [vec![2], vec![4]], "tried again with the new one");
            (vec![], true)
        });
        inbox.saved();
        assert_eq!(inbox.cursor(), Some(4));
        assert!(inbox.settled() && !inbox.stuck());
    }

    #[test]
    fn a_held_update_sent_again_is_kept_once() {
        let mut inbox = Inbox::new(0);
        inbox.receive(vec![update(1)]);
        inbox.apply(|_| (vec![0], false));
        inbox.receive(vec![update(1)]);
        inbox.apply(|updates| {
            assert_eq!(updates.len(), 1);
            (vec![0], false)
        });
        assert_eq!(inbox.cursor(), Some(0));
    }

    #[test]
    fn a_replay_of_what_is_here_needs_no_save() {
        let mut inbox = Inbox::new(0);
        inbox.receive(vec![update(1), update(2)]);
        assert!(!inbox.apply(|_| (vec![], false)));
        assert_eq!(inbox.cursor(), Some(2));
    }

    #[test]
    fn a_recreated_room_restarts_the_count() {
        let mut inbox = Inbox::new(90);
        inbox.restart();
        assert_eq!(inbox.cursor(), Some(0));
    }
}
