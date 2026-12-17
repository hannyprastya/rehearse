//! A TCP port on a wired iPhone's own loopback, reached through this Mac's `usbmuxd`, as
//! Xcode reaches its devices: what listens there only for its own iPhone is reached over the
//! cable, and asks nothing of the iPhone's network or its person.
//!
//! `usbmuxd` speaks property lists behind a 16-byte header: `ListDevices` names each device
//! with a number, and `Connect` makes the socket it is sent on a pipe to a port on that device.
//!
//! `usbmuxd` is a Unix socket, on a Mac; elsewhere [`connect`] says so, and the rest is unused
//! but for its tests.
#![cfg_attr(not(unix), allow(dead_code, unused_imports))]

use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
#[cfg(unix)]
use tokio::net::UnixStream;

const SOCKET: &str = "/var/run/usbmuxd";
/// The header's version, and the kind of message that holds a property list.
const VERSION: u32 = 1;
const PLIST: u32 = 8;
/// The longest an answer may be: a list of a few devices is a few kilobytes.
const LONGEST: usize = 1 << 20;
const LIMIT: Duration = Duration::from_secs(10);

/// One message's property list: a dictionary of strings and numbers.
pub fn request(entries: &[(&str, Entry)]) -> String {
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
         \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n",
    );
    for (key, value) in entries {
        out.push_str(&format!("<key>{key}</key>\n"));
        match value {
            Entry::Text(t) => out.push_str(&format!("<string>{t}</string>\n")),
            Entry::Number(n) => out.push_str(&format!("<integer>{n}</integer>\n")),
        }
    }
    out.push_str("</dict>\n</plist>\n");
    out
}

pub enum Entry<'a> {
    Text(&'a str),
    Number(u64),
}

/// The keys of a property list with the text or number each holds, in their order: nested
/// dictionaries come flat, each key where it stands.
pub fn scalars(plist: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = plist;
    while let Some(at) = rest.find("<key>") {
        rest = &rest[at + 5..];
        let Some(end) = rest.find("</key>") else { break };
        let key = rest[..end].to_string();
        rest = rest[end + 6..].trim_start();
        let value = ["string", "integer"].iter().find_map(|tag| {
            let open = format!("<{tag}>");
            let inner = rest.strip_prefix(open.as_str())?;
            Some(inner[..inner.find('<')?].to_string())
        });
        if let Some(v) = value {
            out.push((key, v));
        }
    }
    out
}

/// The number `usbmuxd` knows a device by, from its `ListDevices` answer and the device's UDID.
pub fn device_id(list: &str, udid: &str) -> Option<u64> {
    let bare = |s: &str| s.replace('-', "").to_ascii_lowercase();
    let mut last = None;
    for (key, value) in scalars(list) {
        match key.as_str() {
            "DeviceID" => last = value.parse().ok(),
            "SerialNumber" if bare(&value) == bare(udid) => return last,
            _ => {}
        }
    }
    None
}

async fn send(s: &mut (impl AsyncWriteExt + Unpin), plist: &str) -> std::io::Result<()> {
    let body = plist.as_bytes();
    let mut message = Vec::with_capacity(16 + body.len());
    for word in [16 + body.len() as u32, VERSION, PLIST, 1] {
        message.extend_from_slice(&word.to_le_bytes());
    }
    message.extend_from_slice(body);
    s.write_all(&message).await
}

async fn receive(s: &mut (impl AsyncReadExt + Unpin)) -> std::io::Result<String> {
    let mut header = [0u8; 16];
    s.read_exact(&mut header).await?;
    let length = u32::from_le_bytes([header[0], header[1], header[2], header[3]]) as usize;
    if !(16..=LONGEST).contains(&length) {
        return Err(std::io::Error::other(format!("usbmuxd sent a message {length} bytes long")));
    }
    let mut body = vec![0u8; length - 16];
    s.read_exact(&mut body).await?;
    Ok(String::from_utf8_lossy(&body).into_owned())
}

fn client<'a>(kind: &'a str) -> Vec<(&'a str, Entry<'a>)> {
    vec![
        ("MessageType", Entry::Text(kind)),
        ("ClientVersionString", Entry::Text("rehearse")),
        ("ProgName", Entry::Text("rehearse")),
    ]
}

/// A connection to `port` on the iPhone's own loopback; an error when nothing listens there yet.
#[cfg(unix)]
pub async fn connect(udid: &str, port: u16) -> Result<UnixStream, String> {
    let exchange = async {
        let mut list = UnixStream::connect(SOCKET).await.map_err(|e| format!("can't reach usbmuxd: {e}"))?;
        send(&mut list, &request(&client("ListDevices"))).await.map_err(|e| e.to_string())?;
        let devices = receive(&mut list).await.map_err(|e| e.to_string())?;
        let id = device_id(&devices, udid).ok_or_else(|| format!("usbmuxd does not see {udid} on the cable"))?;
        let mut s = UnixStream::connect(SOCKET).await.map_err(|e| format!("can't reach usbmuxd: {e}"))?;
        let mut asked = client("Connect");
        asked.push(("DeviceID", Entry::Number(id)));
        // The port as the network orders it, read as the Mac's own number.
        asked.push(("PortNumber", Entry::Number(u64::from(port.to_be()))));
        send(&mut s, &request(&asked)).await.map_err(|e| e.to_string())?;
        let answer = receive(&mut s).await.map_err(|e| e.to_string())?;
        match scalars(&answer).into_iter().find(|(k, _)| k == "Number").map(|(_, v)| v) {
            Some(n) if n == "0" => Ok(s),
            n => Err(format!("nothing listens at port {port} on the iPhone (usbmuxd: {})", n.unwrap_or_default())),
        }
    };
    tokio::time::timeout(LIMIT, exchange).await.map_err(|_| "usbmuxd did not answer".to_string())?
}

/// Off a Mac there is no `usbmuxd`, and no iPhone on the cable.
#[cfg(not(unix))]
pub async fn connect(udid: &str, _port: u16) -> Result<tokio::net::TcpStream, String> {
    Err(format!("{udid}: an iPhone on the cable is reached from a Mac"))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_request_is_a_dictionary() {
        let r = request(&[("MessageType", Entry::Text("Connect")), ("PortNumber", Entry::Number(5))]);
        assert!(r.contains("<key>MessageType</key>\n<string>Connect</string>"));
        assert!(r.contains("<key>PortNumber</key>\n<integer>5</integer>"));
        assert_eq!(scalars(&r), [("MessageType".into(), "Connect".into()), ("PortNumber".into(), "5".into())]);
    }

    #[test]
    fn a_device_is_found_by_its_udid() {
        let list = "<plist><dict><key>DeviceList</key><array>\
            <dict><key>DeviceID</key><integer>3</integer><key>MessageType</key><string>Attached</string>\
            <key>Properties</key><dict><key>ConnectionType</key><string>USB</string><key>DeviceID</key>\
            <integer>3</integer><key>SerialNumber</key><string>00008027-001808943413002E</string></dict></dict>\
            <dict><key>DeviceID</key><integer>64</integer><key>Properties</key><dict><key>DeviceID</key>\
            <integer>64</integer><key>SerialNumber</key><string>00008120001E04903AD8C01E</string></dict></dict>\
            </array></dict></plist>";
        assert_eq!(device_id(list, "00008120-001E04903AD8C01E"), Some(64), "with or without its dash");
        assert_eq!(device_id(list, "00008027-001808943413002E"), Some(3));
        assert_eq!(device_id(list, "nope"), None);
    }

    #[test]
    fn the_port_goes_in_the_networks_order() {
        assert_eq!(58200u16.to_be(), if cfg!(target_endian = "little") { 0x58e3 } else { 58200 });
    }
}
