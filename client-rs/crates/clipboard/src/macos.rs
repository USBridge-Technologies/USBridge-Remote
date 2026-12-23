//! macOS: the general pasteboard.

use std::{io, path::PathBuf};

use objc2::{AnyThread, rc::{Retained, autoreleasepool}, runtime::ProtocolObject};
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSPasteboard, NSPasteboardTypeFileURL, NSPasteboardTypePNG, NSPasteboardTypeString, NSPasteboardTypeTIFF, NSPasteboardWriting};
use objc2_foundation::{NSArray, NSData, NSDictionary, NSString, NSURL};

use super::{Clipboard, Raw};

#[derive(Default)]
pub struct System {}

fn paths(board: &NSPasteboard) -> Vec<PathBuf> {
    let Some(items) = board.pasteboardItems() else { return Vec::new() };
    // SAFETY: a constant of the system.
    let kind = unsafe { NSPasteboardTypeFileURL };
    // The address may be a number instead of a name; a file URL gives the path.
    let path = |url: Retained<NSString>| NSURL::URLWithString(&url)?.filePathURL()?.path();
    items.iter().filter_map(|item| path(item.stringForType(kind)?)).map(|p| p.to_string().into()).collect()
}

fn png(board: &NSPasteboard) -> Option<Retained<NSData>> {
    // SAFETY: a constant of the system.
    board.dataForType(unsafe { NSPasteboardTypePNG })
}

/// Screenshots are in this format.
fn tiff(board: &NSPasteboard) -> Option<Retained<NSData>> {
    // SAFETY: a constant of the system, and no properties for the file.
    unsafe {
        let picture = NSBitmapImageRep::imageRepWithData(&*board.dataForType(NSPasteboardTypeTIFF)?)?;
        picture.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
    }
}

impl Clipboard for System {
    fn stamp(&mut self) -> io::Result<u64> {
        Ok(autoreleasepool(|_| NSPasteboard::generalPasteboard().changeCount()) as u64)
    }

    fn read(&mut self) -> io::Result<Option<Raw>> {
        Ok(autoreleasepool(|_| {
            let board = NSPasteboard::generalPasteboard();
            let files = paths(&board);
            if !files.is_empty() {
                return Some(Raw::Files(files));
            }
            // SAFETY: a constant of the system.
            let text = || board.stringForType(unsafe { NSPasteboardTypeString }).map(|t| t.to_string()).filter(|t| !t.is_empty());
            let image = |data: Retained<NSData>| Raw::Image(data.to_vec());
            // Programs like Word copy text and a picture of it.
            png(&board).map(image).or_else(|| text().map(Raw::Text)).or_else(|| tiff(&board).map(image))
        }))
    }

    fn write(&mut self, what: &Raw) -> io::Result<()> {
        let done = autoreleasepool(|_| {
            let board = NSPasteboard::generalPasteboard();
            board.clearContents();
            // SAFETY: constants of the system.
            unsafe {
                match what {
                    Raw::Text(text) => board.setString_forType(&NSString::from_str(text), NSPasteboardTypeString),
                    Raw::Image(png) => {
                        let data = NSData::with_bytes(png);
                        let done = board.setData_forType(Some(&data), NSPasteboardTypePNG);
                        // Older programs know only this one.
                        if let Some(tiff) = NSBitmapImageRep::initWithData(NSBitmapImageRep::alloc(), &data).and_then(|p| p.TIFFRepresentation()) {
                            board.setData_forType(Some(&tiff), NSPasteboardTypeTIFF);
                        }
                        done
                    }
                    Raw::Files(paths) => {
                        let urls: Vec<_> = paths.iter().map(|p| ProtocolObject::<dyn NSPasteboardWriting>::from_retained(NSURL::fileURLWithPath(&NSString::from_str(&p.to_string_lossy())))).collect();
                        board.writeObjects(&NSArray::from_retained_slice(&urls))
                    }
                }
            }
        });
        if done { Ok(()) } else { Err(io::Error::other("macOS did not take it")) }
    }
}
