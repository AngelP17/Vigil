use byteorder::{LittleEndian, ReadBytesExt, WriteBytesExt};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{ErrorKind, Read, Write};
use thiserror::Error;
use vigil_core::store::{ForgeStore, StorageError};
use vigil_core::types::DataNode;

#[derive(Error, Debug)]
pub enum CarError {
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Serialization error: {0}")]
    Bincode(String),
    #[error("Storage error: {0}")]
    Storage(#[from] StorageError),
    #[error("Invalid magic")]
    InvalidMagic,
    #[error("Archive does not hold one complete chain for {0}: {1}")]
    BrokenChain(String, String),
}

impl From<Box<bincode::ErrorKind>> for CarError {
    fn from(e: Box<bincode::ErrorKind>) -> Self {
        CarError::Bincode(e.to_string())
    }
}

pub struct ImportReport {
    pub imported: usize,
    pub skipped: usize,
}

/// Length prefix of the next record, or None at a clean end of the archive.
fn next_record_len<R: Read>(reader: &mut R) -> Result<Option<u16>, CarError> {
    let mut first = [0u8; 1];
    match reader.read_exact(&mut first) {
        Ok(()) => Ok(Some(u16::from_le_bytes([first[0], reader.read_u8()?]))),
        Err(error) if error.kind() == ErrorKind::UnexpectedEof => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// Walks every imported chain from its newest record to its first one, and returns
/// the sensors whose newest record in this store should move forward.
fn chain_heads(
    store: &ForgeStore,
    nodes: &HashMap<String, DataNode>,
) -> Result<BTreeMap<String, String>, CarError> {
    let parents: HashSet<&String> = nodes
        .values()
        .filter_map(|node| node.parent_hash.as_ref())
        .collect();
    let mut newest: BTreeMap<&str, Vec<&String>> = BTreeMap::new();
    for (hash, node) in nodes {
        let heads = newest.entry(&node.sensor_id).or_default();
        if !parents.contains(hash) {
            heads.push(hash);
        }
    }

    let mut updates = BTreeMap::new();
    for (sensor, heads) in newest {
        let broken = |reason: String| CarError::BrokenChain(sensor.to_string(), reason);
        let [head] = heads[..] else {
            return Err(broken(format!("{} newest records", heads.len())));
        };
        let current = store.get_latest_hash(sensor)?;
        let mut extends_current = current.is_none();
        let mut next = Some(head.clone());
        while let Some(hash) = next {
            extends_current |= current.as_ref() == Some(&hash);
            let node = match nodes.get(&hash) {
                Some(node) => node.clone(),
                None => store
                    .get(&hash)?
                    .ok_or_else(|| broken(format!("record {hash} is missing")))?,
            };
            if node.sensor_id != sensor {
                return Err(broken(format!("record {hash} belongs to another sensor")));
            }
            next = node.parent_hash;
        }
        if extends_current {
            updates.insert(sensor.to_string(), head.clone());
        } else if !store
            .get_history(sensor, usize::MAX)?
            .iter()
            .any(|node| &node.data_hash == head)
        {
            return Err(broken("it diverged from the chain in this store".into()));
        }
    }
    Ok(updates)
}

pub struct CarExporter;

impl CarExporter {
    pub fn export_all<W: Write>(store: &ForgeStore, mut writer: W) -> Result<usize, CarError> {
        let mut count = 0;
        writer.write_all(b"FORG")?;
        writer.write_u32::<LittleEndian>(1)?;

        for item in store.iter_data() {
            let (hash, node) = item?;
            let data = bincode::serialize(&node)?;

            writer.write_u16::<LittleEndian>(hash.len() as u16)?;
            writer.write_all(hash.as_bytes())?;
            writer.write_u32::<LittleEndian>(data.len() as u32)?;
            writer.write_all(&data)?;
            count += 1;
        }
        Ok(count)
    }

    /// Imports an archive after checking all of it. A cut-off file, an edited or
    /// missing record, or a chain that diverged from this store's is an error, and
    /// nothing is written.
    pub fn import<R: Read>(store: &ForgeStore, mut reader: R) -> Result<ImportReport, CarError> {
        let mut magic = [0u8; 4];
        reader.read_exact(&mut magic)?;
        if &magic != b"FORG" {
            return Err(CarError::InvalidMagic);
        }
        let _ = reader.read_u32::<LittleEndian>()?;

        let mut nodes = HashMap::new();
        while let Some(hash_len) = next_record_len(&mut reader)? {
            let mut hash_buf = vec![0u8; hash_len as usize];
            reader.read_exact(&mut hash_buf)?;
            let hash = String::from_utf8_lossy(&hash_buf).to_string();

            let data_len = reader.read_u32::<LittleEndian>()?;
            let mut data_buf = vec![0u8; data_len as usize];
            reader.read_exact(&mut data_buf)?;

            let node: DataNode = bincode::deserialize(&data_buf)?;
            if node.data_hash != hash || !node.verify_integrity() {
                return Err(StorageError::Corruption(hash).into());
            }
            nodes.insert(hash, node);
        }

        let new_heads = chain_heads(store, &nodes)?;
        let mut report = ImportReport {
            imported: 0,
            skipped: 0,
        };
        for (hash, node) in &nodes {
            if store.get(hash)?.is_some() {
                report.skipped += 1;
            } else {
                store.insert_raw(hash, node)?;
                report.imported += 1;
            }
        }
        for (sensor, head) in new_heads {
            store.update_index(&sensor, &head)?;
        }
        Ok(report)
    }

    /// Export the Merkle chain for one sensor as a FORG CAR stream (oldest → newest parent chain).
    pub fn export_sensor<W: Write>(
        store: &ForgeStore,
        sensor_id: &str,
        mut writer: W,
    ) -> Result<usize, CarError> {
        let mut history = store.get_history(sensor_id, usize::MAX)?;
        history.reverse();
        writer.write_all(b"FORG")?;
        writer.write_u32::<LittleEndian>(1)?;
        let mut count = 0;
        for node in history {
            let hash = &node.data_hash;
            let data = bincode::serialize(&node)?;
            writer.write_u16::<LittleEndian>(hash.len() as u16)?;
            writer.write_all(hash.as_bytes())?;
            writer.write_u32::<LittleEndian>(data.len() as u32)?;
            writer.write_all(&data)?;
            count += 1;
        }
        Ok(count)
    }
}
