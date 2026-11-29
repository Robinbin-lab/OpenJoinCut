use openjoincut_engine::{batch, staging::Execution};

#[test]
fn withdrawn_staging_is_rejected_before_input_or_output_access() {
    let mut settings=batch::Settings::default();
    settings.execution.mode="ssd".into();
    settings.execution.work_dir="/not-accessed/openjoincut-work".into();
    let error=batch::plan("must-not-launch-ffprobe",&[],&settings,"20261114_1200").unwrap_err();
    assert!(error.contains("SSD 中转暂不提供"),"{error}");
    assert!(batch::execution_check(&[],&settings,&[]).unwrap_err().contains("SSD 中转暂不提供"));
}

#[test]
fn legacy_staging_settings_remain_readable_without_silent_conversion() {
    let old:Execution=serde_json::from_value(serde_json::json!({"mode":"ssd","work_dir":"/old/work","verification":"decode"})).unwrap();
    assert_eq!(old.mode,"ssd");
    assert_eq!(old.verification,"sha256");
    assert!(old.validate().is_ok());
    assert!(old.validate_new_task().is_err());
    let settings=batch::Settings{execution:old,..Default::default()};
    assert!(settings.validate().is_ok(),"old projects must remain readable");
    assert!(settings.validate_new_task().is_err());
}

#[test]
fn direct_processing_does_not_add_an_apfs_only_output_rule() {
    let direct=Execution::default();
    assert!(direct.validate_new_task().is_ok());
    // Filesystem capability and save-retry checks remain in the existing output layer.
    assert!(!direct.enabled());
}
