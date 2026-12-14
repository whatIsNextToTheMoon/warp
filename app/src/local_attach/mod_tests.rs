use super::{Reply, Request, Session, Size, decode, encode, label, paste_text};

#[test]
fn local_attach_packet_round_trip() {
    let request = Request::Sync {
        id: 7,
        size: Size { cols: 80, rows: 24 },
        input: b"hello".to_vec(),
    };
    let packet = encode(&request, super::MAX_REQUEST).unwrap();
    let len = u32::from_be_bytes(packet[..4].try_into().unwrap()) as usize;
    let decoded: Request = decode(&packet[4..4 + len]).unwrap();
    assert!(matches!(
        decoded,
        Request::Sync {
            id: 7,
            size: Size { cols: 80, rows: 24 },
            ..
        }
    ));
}

#[test]
fn local_attach_packet_rejects_oversized_payload() {
    let request = Reply::Sessions(vec![Session {
        id: 1,
        location: String::new(),
        agent: String::new(),
        status: String::new(),
        title: "x".repeat(256),
        directory: String::new(),
    }]);
    assert!(encode(&request, 8).is_err());
}

#[test]
fn local_attach_rejects_truncated_or_extra_request_data() {
    let packet = encode(&Request::Select(Some(3)), super::MAX_REQUEST).unwrap();
    assert!(decode::<Request>(&packet[4..packet.len() - 1]).is_err());
    let mut extra = packet[4..].to_vec();
    extra.push(0);
    assert!(decode::<Request>(&extra).is_err());
}

#[test]
fn local_attach_size_is_bounded() {
    assert!(Size::viewport(12, 5).is_ok());
    assert!(Size::viewport(11, 5).is_err());
    assert!(Size::viewport(12, 4).is_err());
    assert_eq!(
        Size::viewport(u16::MAX, u16::MAX).unwrap(),
        Size {
            cols: 320,
            rows: 150
        }
    );
    assert!(!Size { cols: 11, rows: 4 }.valid());
}

#[test]
fn local_attach_labels_and_paste_filter_controls() {
    assert_eq!(label("a\x1b[31mb\n"), "a[31mb");
    assert_eq!(paste_text("a\x1b[31mb\n\t\r"), "a[31mb\n\t\r");
}
