//! A song's beats as times, worked out again only when the song changed.

use mae_core::show::Song;
use mae_core::tempo::Timeline;

#[derive(Default)]
pub(crate) struct Shown {
    song: Option<Song>,
    time: Timeline,
}

impl Shown {
    pub(crate) fn get(&mut self, song: &Song) -> &Timeline {
        if self.song.as_ref() != Some(song) {
            self.time = Timeline::new(song);
            self.song = Some(song.clone());
        }
        &self.time
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_the_song() {
        let mut shown = Shown::default();
        let mut song = Song {
            bars: 4,
            count_in: 0,
            ..Song::default()
        };
        assert_eq!(shown.get(&song).beats.len(), 16);
        song.bars = 8;
        assert_eq!(shown.get(&song).beats.len(), 32);
    }
}
