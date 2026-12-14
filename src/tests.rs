use super::*;

struct PackageDir(PathBuf);

impl PackageDir {
    fn new() -> std::io::Result<Self> {
        let path = std::env::temp_dir()
            .canonicalize()?
            .join(format!("svod-ui-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&path)?;
        Ok(Self(path))
    }
}

impl Drop for PackageDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[tokio::test]
async fn only_a_bounded_package_index_is_available() -> Result<(), Box<dyn std::error::Error>> {
    let package = PackageDir::new()?;
    let ui = package.0.join("ui");
    let index = ui.join("index.html");
    assert!(ui_asset(&package.0).await?.is_none());

    tokio::fs::create_dir(&ui).await?;
    tokio::fs::create_dir(&index).await?;
    assert!(ui_asset(&package.0).await?.is_none());
    tokio::fs::remove_dir(&index).await?;

    let html = "<!doctype html><h1>Плагин</h1>";
    tokio::fs::write(&index, html).await?;
    let asset = ui_asset(&package.0).await?.ok_or("missing package index")?;
    assert_eq!(read_document(asset.clone()).await?, html);

    tokio::fs::OpenOptions::new()
        .write(true)
        .open(index)
        .await?
        .set_len(MAX_DOCUMENT_BYTES + 1)
        .await?;
    assert!(ui_asset(&package.0).await?.is_none());
    assert!(matches!(
        read_document(asset).await,
        Err(AppError::NotFound)
    ));
    Ok(())
}

#[cfg(unix)]
#[tokio::test]
async fn an_index_symlink_or_symlinked_ui_directory_cannot_leave_the_package()
-> Result<(), Box<dyn std::error::Error>> {
    let package = PackageDir::new()?;
    let external = PackageDir::new()?;
    let target = external.0.join("index.html");
    tokio::fs::write(&target, "private").await?;

    let ui = package.0.join("ui");
    tokio::fs::create_dir(&ui).await?;
    tokio::fs::symlink(target, ui.join("index.html")).await?;
    assert!(ui_asset(&package.0).await?.is_none());

    tokio::fs::remove_file(ui.join("index.html")).await?;
    tokio::fs::remove_dir(&ui).await?;
    tokio::fs::symlink(&external.0, ui).await?;
    assert!(ui_asset(&package.0).await?.is_none());
    Ok(())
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
