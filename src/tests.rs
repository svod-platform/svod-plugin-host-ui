use super::*;

#[test]
fn frame_calls_do_not_accept_a_source_override_or_raw_route() {
    for operation in [
        json!({"op":"submit","name":"read","variant":"page","args":{},"connection":"other"}),
        json!({"op":"command","name":"write","payload":{},"uid":"someone"}),
        json!({"op":"fetch","path":"/admin"}),
        json!({"op":"update","revision":"1","values":{}}),
    ] {
        assert!(serde_json::from_value::<UiOperation>(operation).is_err());
    }
}

#[test]
fn a_stale_frame_cannot_round_a_revision_into_the_current_generation() -> Result<(), AppError> {
    let revision = Revision {
        revision: "9007199254740993".into(),
    }
    .number()?;
    for current in [revision - 1, revision + 1] {
        let snapshot = svod_plugin_host::Snapshot {
            revision: current,
            ..Default::default()
        };
        assert!(matches!(
            snapshot.check_revision(revision),
            Err(AppError::Conflict(_))
        ));
    }
    assert!(matches!(
        Revision {
            revision: "-1".into()
        }
        .number(),
        Err(AppError::BadRequest(_))
    ));
    Ok(())
}
