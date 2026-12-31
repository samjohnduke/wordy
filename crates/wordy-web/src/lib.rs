//! The desktop exporter, compiled for the browser so both apps write the same files.

use wasm_bindgen::prelude::*;
use wordy_doc::Project;
use wordy_export::archive::Backup as Zip;
use wordy_export::snippet::{self, SnippetOptions, SnippetSize};
use wordy_export::{compile, file_stem, render, CompileOptions, Compiled, Format};

fn js_error(error: anyhow::Error) -> JsError {
    JsError::new(&format!("{error:#}"))
}

#[wasm_bindgen(start)]
pub fn start() {
    #[cfg(target_arch = "wasm32")]
    console_error_panic_hook::set_once();
}

#[wasm_bindgen]
pub struct Book(Compiled);

#[wasm_bindgen]
impl Book {
    #[wasm_bindgen(constructor)]
    pub fn new(snapshot: &[u8], title: String, author: String, scene_titles: bool) -> Result<Book, JsError> {
        let project = Project::from_snapshot(snapshot).map_err(js_error)?;
        let options = CompileOptions {
            title,
            author,
            scene_titles,
            separator: None,
        };
        Ok(Book(compile(&project, &options)))
    }

    #[wasm_bindgen(getter)]
    pub fn chapters(&self) -> usize {
        self.0.chapters.len()
    }

    #[wasm_bindgen(getter)]
    pub fn scenes(&self) -> usize {
        self.0.scene_count()
    }

    #[wasm_bindgen(getter)]
    pub fn words(&self) -> usize {
        self.0.word_count()
    }

    pub fn render(&self, extension: &str) -> Result<Vec<u8>, JsError> {
        let format = Format::ALL
            .into_iter()
            .find(|format| format.extension() == extension)
            .ok_or_else(|| JsError::new("unknown format"))?;
        render(&self.0, format).map_err(js_error)
    }
}

#[wasm_bindgen(js_name = fileStem)]
pub fn stem(title: &str) -> String {
    file_stem(title)
}

#[wasm_bindgen]
pub fn picture(text: &str, attribution: String, wide: bool, dark: bool) -> Result<Vec<u8>, JsError> {
    let size = if wide { SnippetSize::Wide } else { SnippetSize::Square };
    let options = SnippetOptions {
        size,
        dark,
        attribution,
    };
    snippet::render(text, &options).map_err(js_error)
}

#[wasm_bindgen]
pub struct Backup(Zip);

#[wasm_bindgen]
impl Backup {
    #[wasm_bindgen(constructor)]
    pub fn new(folder: &str, snapshot: &[u8]) -> Result<Backup, JsError> {
        let project = Project::from_snapshot(snapshot).map_err(js_error)?;
        let mut zip = Zip::new(folder);
        zip.add("project.loro", snapshot).map_err(js_error)?;
        let json = wordy_doc::storage::json_mirror(&project.doc).map_err(js_error)?;
        zip.add("project.json", json.as_bytes()).map_err(js_error)?;
        Ok(Backup(zip))
    }

    pub fn add(&mut self, path: &str, bytes: &[u8]) -> Result<(), JsError> {
        self.0.add(path, bytes).map_err(js_error)
    }

    pub fn finish(self) -> Result<Vec<u8>, JsError> {
        self.0.finish().map_err(js_error)
    }
}
