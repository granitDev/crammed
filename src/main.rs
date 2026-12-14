mod audio;
mod memory;
mod render;

use std::thread;
use std::time::{Duration, Instant};

use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::xproto::{
    AtomEnum, ChangeWindowAttributesAux, ConnectionExt, CreateGCAux, CreateWindowAux, EventMask,
    ImageFormat, PropMode, Screen, WindowClass,
};
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

const INITIAL_SIZE: u16 = 300;
const REFRESH_INTERVAL: Duration = Duration::from_secs(1);
const POLL_INTERVAL: Duration = Duration::from_millis(50);
const WARN_THRESHOLD: f64 = 0.80;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (conn, screen_num) = RustConnection::connect(None)?;
    let screen = &conn.setup().roots[screen_num];
    let depth = screen.root_depth;
    let rgb_shifts = find_rgb_shifts(screen);

    let win = conn.generate_id()?;
    let gc = conn.generate_id()?;

    let wm_protocols = conn.intern_atom(false, b"WM_PROTOCOLS")?.reply()?.atom;
    let wm_delete_window = conn.intern_atom(false, b"WM_DELETE_WINDOW")?.reply()?.atom;

    conn.create_window(
        depth,
        win,
        screen.root,
        0,
        0,
        INITIAL_SIZE,
        INITIAL_SIZE,
        0,
        WindowClass::INPUT_OUTPUT,
        screen.root_visual,
        &CreateWindowAux::new()
            .background_pixel(0x0012_1418)
            .event_mask(EventMask::EXPOSURE | EventMask::STRUCTURE_NOTIFY),
    )?;

    conn.change_property8(
        PropMode::REPLACE,
        win,
        AtomEnum::WM_NAME,
        AtomEnum::STRING,
        b"crammed",
    )?;
    conn.change_property32(
        PropMode::REPLACE,
        win,
        wm_protocols,
        AtomEnum::ATOM,
        &[wm_delete_window],
    )?;

    conn.create_gc(gc, win, &CreateGCAux::new())?;
    conn.change_window_attributes(
        win,
        &ChangeWindowAttributesAux::new()
            .backing_store(x11rb::protocol::xproto::BackingStore::NOT_USEFUL),
    )?;
    conn.map_window(win)?;
    conn.flush()?;

    let mut width = INITIAL_SIZE as usize;
    let mut height = INITIAL_SIZE as usize;
    let mut pixels = vec![0u8; width * height * 4];

    let mut beep = audio::BeepController::new();
    let mut snapshot = memory::sample();
    beep.update(snapshot.usage_ratio, WARN_THRESHOLD);
    let mut last_sample = Instant::now();
    let mut dirty = true;

    loop {
        while let Some(event) = conn.poll_for_event()? {
            match event {
                Event::Expose(e) if e.count == 0 => {
                    dirty = true;
                }
                Event::ConfigureNotify(e) => {
                    let new_w = (e.width as usize).max(1);
                    let new_h = (e.height as usize).max(1);
                    if new_w != width || new_h != height {
                        width = new_w;
                        height = new_h;
                        pixels.resize(width * height * 4, 0);
                        dirty = true;
                    }
                }
                Event::ClientMessage(e)
                    if e.type_ == wm_protocols && e.data.as_data32()[0] == wm_delete_window =>
                {
                    return Ok(());
                }
                _ => {}
            }
        }

        if last_sample.elapsed() >= REFRESH_INTERVAL {
            snapshot = memory::sample();
            beep.update(snapshot.usage_ratio, WARN_THRESHOLD);
            last_sample = Instant::now();
            dirty = true;
        }

        if dirty {
            render::render_frame(&mut pixels, width, height, &snapshot, rgb_shifts);
            present(&conn, win, gc, depth, width, height, &pixels)?;
            dirty = false;
        }

        thread::sleep(POLL_INTERVAL);
    }
}

fn present(
    conn: &RustConnection,
    win: u32,
    gc: u32,
    depth: u8,
    width: usize,
    height: usize,
    pixels: &[u8],
) -> Result<(), Box<dyn std::error::Error>> {
    let row_bytes = width * 4;
    let max_payload = conn
        .maximum_request_bytes()
        .saturating_sub(64)
        .max(row_bytes);
    let max_rows = (max_payload / row_bytes).max(1);

    let mut y = 0;
    while y < height {
        let rows = (height - y).min(max_rows);
        let start = y * row_bytes;
        let end = (y + rows) * row_bytes;
        conn.put_image(
            ImageFormat::Z_PIXMAP,
            win,
            gc,
            width as u16,
            rows as u16,
            0,
            y as i16,
            0,
            depth,
            &pixels[start..end],
        )?;
        y += rows;
    }

    conn.flush()?;
    Ok(())
}

fn find_rgb_shifts(screen: &Screen) -> (u32, u32, u32) {
    for depth in &screen.allowed_depths {
        for visual in &depth.visuals {
            if visual.visual_id == screen.root_visual {
                return (
                    visual.red_mask.trailing_zeros(),
                    visual.green_mask.trailing_zeros(),
                    visual.blue_mask.trailing_zeros(),
                );
            }
        }
    }
    (16, 8, 0)
}
