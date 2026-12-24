use std::io::Cursor;
use tempfile::tempdir;
use vigil_core::{merkle, ForgeStore};
use vigil_sync::CarExporter;

fn chain(dir: &std::path::Path, records: u64) -> anyhow::Result<ForgeStore> {
    let store = ForgeStore::new(dir)?;
    for ts in 1..=records {
        store.put("press", ts as f64, ts)?;
    }
    Ok(store)
}

#[test]
fn an_import_restores_the_whole_chain() -> anyhow::Result<()> {
    let (a, b) = (tempdir()?, tempdir()?);
    let source = chain(a.path(), 20)?;
    let mut archive = Vec::new();
    CarExporter::export_all(&source, &mut archive)?;

    let copy = ForgeStore::new(b.path())?;
    let report = CarExporter::import(&copy, Cursor::new(&archive))?;
    assert_eq!(report.imported, 20);
    assert_eq!(merkle::verify_chain("press", &copy)?.0, 20);
    assert_eq!(copy.sensor_heads()?, source.sensor_heads()?);

    source.put("press", 21.0, 21)?;
    let mut newer = Vec::new();
    CarExporter::export_all(&source, &mut newer)?;
    let report = CarExporter::import(&copy, Cursor::new(&newer))?;
    assert_eq!((report.imported, report.skipped), (1, 20));
    assert_eq!(merkle::verify_chain("press", &copy)?.0, 21);

    let report = CarExporter::import(&copy, Cursor::new(&archive))?;
    assert_eq!((report.imported, report.skipped), (0, 20));
    assert_eq!(merkle::verify_chain("press", &copy)?.0, 21);
    Ok(())
}

#[test]
fn a_cut_off_archive_is_an_error_and_changes_nothing() -> anyhow::Result<()> {
    let (a, b) = (tempdir()?, tempdir()?);
    let source = chain(a.path(), 3)?;
    let mut archive = Vec::new();
    CarExporter::export_all(&source, &mut archive)?;
    let copy = ForgeStore::new(b.path())?;

    // One byte into the length field of the second record.
    let record = (archive.len() - 8) / 3;
    for cut in [archive.len() - 1, archive.len() - record + 1] {
        assert!(CarExporter::import(&copy, Cursor::new(&archive[..cut])).is_err());
        assert!(copy.sensor_heads()?.is_empty());
    }
    Ok(())
}

#[test]
fn an_archive_with_a_missing_record_is_an_error() -> anyhow::Result<()> {
    let (a, b) = (tempdir()?, tempdir()?);
    let source = chain(a.path(), 3)?;
    let oldest = source.get_history("press", 3)?[2].data_hash.clone();
    source
        .get_db()
        .remove(format!("data:{oldest}").as_bytes())?;
    let mut archive = Vec::new();
    CarExporter::export_all(&source, &mut archive)?;
    let copy = ForgeStore::new(b.path())?;
    assert!(CarExporter::import(&copy, Cursor::new(&archive)).is_err());
    Ok(())
}

#[test]
fn a_diverged_chain_is_not_imported_over_this_one() -> anyhow::Result<()> {
    let (a, b) = (tempdir()?, tempdir()?);
    let source = chain(a.path(), 2)?;
    let mut archive = Vec::new();
    CarExporter::export_all(&source, &mut archive)?;
    let copy = ForgeStore::new(b.path())?;
    let own = copy.put("press", 99.0, 5)?;
    assert!(CarExporter::import(&copy, Cursor::new(&archive)).is_err());
    assert_eq!(copy.get_latest_hash("press")?, Some(own));
    Ok(())
}
