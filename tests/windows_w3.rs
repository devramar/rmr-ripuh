use ripuh::platform::windows::protocol::{self, MAX_FRAME, Operation, Request, Response};

#[test]
fn typed_broker_operations_round_trip() {
    for operation in [
        Operation::Ping,
        Operation::Start("test-app".into()),
        Operation::Stop("test-app".into()),
        Operation::Restart("test-app".into()),
        Operation::Remove("test-app".into()),
    ] {
        let encoded = protocol::encode(&Request::new(operation)).unwrap();
        assert_eq!(encoded.last(), Some(&b'\n'));
        let request = Request::decode(&encoded[..encoded.len() - 1]).unwrap();
        assert_eq!(protocol::encode(&request).unwrap(), encoded);
    }
}

#[test]
fn broker_rejects_unknown_versions_operations_and_oversized_frames() {
    assert!(Request::decode(br#"{"version":2,"operation":{"kind":"ping"}}"#).is_err());
    assert!(
        Request::decode(br#"{"version":1,"operation":{"kind":"exec","value":"cmd.exe"}}"#).is_err()
    );
    assert!(Request::decode(br#"{"version":1,"operation":{"kind":"ping"},"extra":true}"#).is_err());
    assert!(Request::decode(b"not-json").is_err());
    assert!(Request::decode(&vec![b'x'; MAX_FRAME]).is_err());
    assert!(protocol::encode(&Request::new(Operation::Start("x".repeat(MAX_FRAME)))).is_err());
}

#[test]
fn broker_propagates_errors_and_rejects_incompatible_replies() {
    let ok = protocol::encode(&Response::from_result(Ok(()))).unwrap();
    assert!(Response::decode(&ok).is_ok());
    let failure = protocol::encode(&Response::from_result(Err(
        ripuh::error::RipuhError::Message("refused".into()),
    )))
    .unwrap();
    assert!(
        Response::decode(&failure)
            .unwrap_err()
            .to_string()
            .contains("refused")
    );
    assert!(Response::decode(br#"{"version":2,"error":null}"#).is_err());
}
