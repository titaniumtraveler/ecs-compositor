#[macro_export]
macro_rules! new_id {
    ($conn:expr, $obj:ident) => {{
        let id;
        (id, $obj) = $conn.new_object();
        id
    }};
}

// mod buffer;
pub mod buf;
pub mod buf2;
pub mod client;
pub mod connection;
pub mod dispatch;
mod drive_io;
pub mod handle;
pub mod msg_io;
