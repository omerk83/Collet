//! `assembly.export_step`: writes what [`Session::assembly_step`] makes to a file (task 18-5).

use collet_commands::builtin::{ExportAssembly, Exported};
use collet_commands::{BusError, CommandError};
use serde_json::Value;

use super::{Session, write_atomically};

fn rejected(message: impl Into<String>) -> BusError {
    BusError::Command(CommandError::Rejected(message.into()))
}

impl Session {
    pub(super) fn export_assembly(&mut self, params: Value) -> Result<Value, BusError> {
        let params: ExportAssembly = serde_json::from_value(params)
            .map_err(|e| BusError::Command(CommandError::InvalidParams(e.to_string())))?;
        let target = self.folder().join(&params.path);
        let bytes = self
            .assembly_step(&params.assembly)
            .map_err(|e| rejected(e.to_string()))?;
        write_atomically(&target, &bytes)
            .map_err(|e| rejected(format!("cannot write `{}`: {e}", target.display())))?;
        serde_json::to_value(Exported {
            path: target.display().to_string(),
            bytes: bytes.len() as u64,
        })
        .map_err(|e| rejected(e.to_string()))
    }
}
