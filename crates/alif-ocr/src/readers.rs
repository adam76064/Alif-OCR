use crate::ai::{Ai, AiSettings, Purse};
use crate::combine::combine;
use crate::lens::Lens;
use crate::page::{only_part, WaraqaEngine};
use crate::place::place;
use crate::screen_ai::{join_pieces, mend, Screen};
use crate::{Runtime, Strictness};
use alif_core::project::Reader;
use alif_core::{BBox, Line, Page, Tongue};
use anyhow::{anyhow, Result};
use image::GrayImage;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

/// Every way of reading a page. Nothing is sent anywhere unless a page asks for [`Reader::Lens`] or
/// [`Reader::Ai`].
pub struct Readers {
    offline: WaraqaEngine,
    lens: Option<Lens>,
    ai: Option<Ai>,
    screen: Screen,
}

impl Readers {
    pub fn load(runtime: &Runtime, models: &Path) -> Result<Self> {
        Ok(Self { offline: WaraqaEngine::load(runtime, models)?, lens: None, ai: None, screen: Screen::default() })
    }

    /// Reading breaks off with an error soon after `stop` is set, so that nobody waits for the end of a page.
    pub fn stop_with(&mut self, stop: Arc<AtomicBool>) {
        self.screen.stop = stop.clone();
        self.offline.stop = stop;
    }

    /// How soon words are marked as doubtful in the pages read from now on.
    pub fn mark(&mut self, strictness: Strictness) {
        self.offline.mark(strictness);
    }

    /// The language of the pages read from now on.
    pub fn speak(&mut self, tongue: Tongue) -> Result<()> {
        self.offline.speak(tongue)
    }

    /// Says which AI service reads the pages that ask for one, and who counts what it costs.
    pub fn use_ai(&mut self, settings: AiSettings, purse: Option<Arc<dyn Purse>>) -> Result<()> {
        let mut ai = Ai::new(settings)?;
        ai.purse = purse;
        self.ai = Some(ai);
        Ok(())
    }

    /// Reads one part of a page, given by its place, as if nothing else stood on it.
    pub fn read_part(&mut self, reader: Reader, image: &GrayImage, area: &BBox) -> Result<Vec<Line>> {
        Ok(self.read(reader, &only_part(image, area))?.1.lines)
    }

    /// Reads a page and returns it with the name of the engine that read it.
    pub fn read(&mut self, reader: Reader, image: &GrayImage) -> Result<(String, Page)> {
        match reader {
            Reader::Offline => {
                let (found, grids) = self.offline.find_lines(image)?;
                Ok(("waraqa-v1".into(), self.offline.build_page(image, found, grids)?))
            }
            Reader::ScreenAi => {
                let pieces = self.screen.read(image)?;
                let (offline, grids) = self.offline.find_lines(image)?;
                let lines = mend(join_pieces(pieces, &offline), &offline);
                Ok((
                    "screen-ai".into(),
                    self.offline.build_page(image, combine(lines, offline, &grids, &self.offline.speller), grids)?,
                ))
            }
            Reader::Lens => {
                // Google goes first: when it cannot be reached, no time is lost.
                let online = self.lens.get_or_insert_default().read(image)?;
                let (offline, grids) = self.offline.find_lines(image)?;
                Ok((
                    "google-lens".into(),
                    self.offline.build_page(image, combine(online, offline, &grids, &self.offline.speller), grids)?,
                ))
            }
            Reader::Ai => {
                let ai = self.ai.as_ref().ok_or_else(|| anyhow!("no AI service was chosen"))?;
                // The service takes seconds to answer, enough for the built-in reader to do its part.
                let (lines, found) = std::thread::scope(|scope| {
                    let lines = scope.spawn(|| ai.read(image));
                    let found = self.offline.find_lines(image);
                    (lines.join().unwrap_or_else(|_| Err(anyhow!("the AI reader failed"))), found)
                });
                let (lines, (offline, grids)) = (lines?, found?);
                let online = place(lines, &offline, image.width() as f32, image.height() as f32);
                Ok((
                    ai.engine(),
                    self.offline.build_page(image, combine(online, offline, &grids, &self.offline.speller), grids)?,
                ))
            }
        }
    }
}
