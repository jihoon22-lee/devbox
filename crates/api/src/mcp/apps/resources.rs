//! A refresh immediately drops the previous read grants. Pages are owned by
//! their pending RPC, so cancellation, timeouts and parse failures publish nothing.
use super::*;

#[derive(Default)]
pub(in crate::mcp) struct Pages {
    epoch: u64,
    next: Option<String>,
    cursors: HashSet<String>,
    bytes: usize,
    count: usize,
    pub(super) permissions: BTreeMap<String, bool>,
    pub(super) visible: Vec<Value>,
}

impl Pages {
    pub(super) fn consume(
        &mut self,
        epoch: u64,
        result: &Value,
        mask: &Redactor,
    ) -> Checked<Option<String>> {
        if epoch != self.epoch {
            return Err("view_resource");
        }
        let entries = result["resources"].as_array().ok_or("view_protocol")?;
        self.count += entries.len();
        self.bytes += safe::json_text(&result["resources"], mask)?.len();
        if self.count > 256 || self.bytes > MAX_JSON {
            return Err("view_too_large");
        }
        for item in entries {
            let uri = item["uri"].as_str().ok_or("view_resource")?;
            if !uri.starts_with("ui://") {
                continue;
            }
            safe::uri(uri)?;
            let allowed = match safe::listed(item, mask) {
                Ok(visible) => {
                    self.visible.push(visible);
                    true
                }
                Err("view_permissions" | "view_resource") => false,
                Err(reason) => return Err(reason),
            };
            if self.permissions.insert(uri.into(), allowed).is_some() {
                return Err("view_resource");
            }
        }
        self.next = match result.get("nextCursor") {
            None | Some(Value::Null) => None,
            Some(Value::String(cursor)) if !cursor.is_empty() && cursor.len() <= 4096 => {
                safe::literal(cursor, mask)?;
                if self.cursors.len() >= 7 || !self.cursors.insert(cursor.clone()) {
                    return Err("view_resource");
                }
                Some(cursor.clone())
            }
            _ => return Err("view_protocol"),
        };
        Ok(self.next.clone())
    }
}

impl Apps {
    pub(super) fn forget_resources(&mut self) {
        self.resource_epoch += 1;
        self.resources.clear();
        self.staging = None;
    }
    pub(super) fn first_page(&mut self) -> Box<Pages> {
        self.forget_resources();
        Box::new(Pages {
            epoch: self.resource_epoch,
            ..Pages::default()
        })
    }
    pub(super) fn inspector_page(&mut self, cursor: Option<&str>) -> Ticket {
        if cursor.is_none() {
            return Ticket::Resources(self.first_page());
        }
        if let Some(pages) = self.staging.take()
            && pages.next.as_deref() == cursor
        {
            return Ticket::Resources(pages);
        }
        self.forget_resources();
        Ticket::Inspector
    }
    pub(super) fn received_page(
        &mut self,
        mut pages: Box<Pages>,
        result: &Value,
        mask: &Redactor,
    ) -> Checked<()> {
        if pages.consume(self.resource_epoch, result, mask)?.is_some() {
            self.staging = Some(pages);
        } else {
            self.resources = pages.permissions;
        }
        Ok(())
    }
}
