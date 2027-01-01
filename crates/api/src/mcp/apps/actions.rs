use super::*;

impl Apps {
    fn receipt(&self, id: &str, mask: &Redactor) -> Checked<&Receipt> {
        if let Some((_, reason)) = self.refused.iter().find(|(failed, _)| failed == id) {
            return Err(*reason);
        }
        let entry = self
            .receipts
            .iter()
            .find(|r| r.id == id)
            .ok_or("view_stale")?;
        if self.resources.get(&entry.uri) == Some(&false) {
            return Err("view_permissions");
        }
        let tool = self.book.tool(&entry.tool)?;
        safe::tool(tool, mask)?;
        if safe::linked(tool)? != Some(entry.uri.as_str()) {
            return Err("tool_list_changed");
        }
        safe::arguments(&entry.input_json, mask)?;
        safe::json_text(
            &crate::connections::parse_json(entry.result_json.as_bytes())
                .map_err(|_| "view_protocol")?,
            mask,
        )?;
        Ok(entry)
    }

    fn result(&self, value: Value, mask: &Redactor) -> Checked<Flow> {
        let view = self.active().ok_or("view_stale")?.to_owned();
        output(Event::Result {
            view,
            json: safe::json_text(&value, mask)?,
        })
    }
    fn validate(&self, view: &str) -> Checked<()> {
        if self.active() == Some(view) {
            Ok(())
        } else {
            Err("view_stale")
        }
    }
    fn tool(&self, name: &str, mask: &Redactor) -> Checked<&Value> {
        let tool = self.book.tool(name)?;
        safe::app_tool(tool, mask)?;
        Ok(tool)
    }

    pub fn command(&mut self, action: Input, mask: &Redactor) -> Checked<Flow> {
        if self.active.as_ref().is_some_and(|v| v.grant.is_some())
            && !matches!(action, Input::Dismiss { .. } | Input::Approve { .. })
        {
            return Err("view_busy");
        }
        match action {
            Input::Open { result_id, uri } => {
                if self.active.is_some() {
                    return Err("view_busy");
                }
                if self.receipt(&result_id, mask)?.uri != uri {
                    return Err("view_resource");
                }
                Ok(request(
                    "resources/read",
                    json!({"uri":uri}),
                    Step::Open { result_id },
                ))
            }
            Input::List { view, what } => {
                self.validate(&view)?;
                match what {
                    McpList::Tools => {
                        let tools = self
                            .book
                            .entries
                            .values()
                            .filter(|t| safe::app_tool(t, mask).is_ok())
                            .collect::<Vec<_>>();
                        self.result(json!({"tools":tools}), mask)
                    }
                    McpList::Resources => Ok(request(
                        "resources/list",
                        json!({}),
                        Step::Resources(self.first_page()),
                    )),
                    McpList::Prompts => Err("view_unsupported"),
                }
            }
            Input::Read { view, uri } => {
                self.validate(&view)?;
                safe::uri(&uri)?;
                safe::literal(&uri, mask)?;
                let listed = self.resources.get(&uri);
                if listed == Some(&false)
                    || !(listed == Some(&true)
                        || self.active.as_ref().is_some_and(|v| v.uri == uri))
                {
                    return Err("view_resource");
                }
                Ok(request(
                    "resources/read",
                    json!({"uri":uri}),
                    Step::Read {
                        uri,
                        revision: self.resource_epoch,
                    },
                ))
            }
            Input::Prepare {
                view,
                name,
                arguments_json,
            } => {
                self.validate(&view)?;
                let definition = self.tool(&name, mask)?.clone();
                safe::arguments(&arguments_json, mask)?;
                let expect = Uuid::new_v4().to_string();
                let event = output(Event::Approval {
                    view: view.clone(),
                    expect: expect.clone(),
                    name: name.clone(),
                    arguments_json: arguments_json.clone(),
                })?;
                self.active.as_mut().ok_or("view_stale")?.grant = Some(Grant {
                    view,
                    expect,
                    name,
                    arguments: arguments_json,
                    definition,
                    request_id: String::new(),
                });
                Ok(event)
            }
            Input::Dismiss { view, expect } => {
                self.consume(&view, &expect)?;
                self.result(json!({}), mask)
            }
            Input::Approve {
                view,
                expect,
                name,
                arguments_json,
            } => {
                let grant = self.consume(&view, &expect)?;
                if grant.name != name || grant.arguments != arguments_json {
                    return Err("view_approval");
                }
                if *self.tool(&name, mask)? != grant.definition {
                    return Err("tool_list_changed");
                }
                safe::arguments(&arguments_json, mask)?;
                let mut headers = Box::<Catalog>::default();
                headers.reset(0);
                Ok(request(
                    "tools/list",
                    json!({}),
                    Step::Refresh {
                        grant,
                        fresh: Book::default(),
                        headers,
                    },
                ))
            }
            Input::Close { .. } => Err("view_stale"), // handled by the driver even with outstanding work
        }
    }
    fn consume(&mut self, view: &str, expect: &str) -> Checked<Grant> {
        self.validate(view)?;
        self.active
            .as_mut()
            .and_then(|v| v.grant.take())
            .filter(|g| g.expect == expect)
            .ok_or("view_approval")
    }

    pub fn finish(&mut self, work: Work, value: Value, mask: &Redactor) -> Checked<Flow> {
        match work.0 {
            Step::Open { result_id } => {
                if self.active.is_some() {
                    return Err("view_busy");
                }
                let item = self.receipt(&result_id, mask)?;
                let html = safe::content(&value, &item.uri, mask)?;
                let view = Uuid::new_v4().to_string();
                let event = output(Event::Opened {
                    view: view.clone(),
                    tool: item.tool.clone(),
                    uri: item.uri.clone(),
                    html,
                    input_json: item.input_json.clone(),
                    result_json: item.result_json.clone(),
                })?;
                self.active = Some(Active {
                    id: view,
                    uri: item.uri.clone(),
                    grant: None,
                });
                Ok(event)
            }
            Step::Read { uri, revision } => {
                if self.resource_epoch != revision {
                    return Err("view_resource");
                }
                let text = safe::content(&value, &uri, mask)?;
                self.result(
                    json!({"contents":[{"uri":uri,"mimeType":MIME,"text":text}]}),
                    mask,
                )
            }
            Step::Resources(mut pages) => {
                if let Some(next) = pages.consume(self.resource_epoch, &value, mask)? {
                    return Ok(request(
                        "resources/list",
                        json!({"cursor":next}),
                        Step::Resources(pages),
                    ));
                }
                let data = json!({"resources":pages.visible});
                let event = self.result(data, mask)?;
                self.resources = pages.permissions;
                Ok(event)
            }
            Step::Refresh {
                grant,
                mut fresh,
                headers,
            } => {
                self.validate(&grant.view)?;
                safe::json_text(&value["tools"], mask)?;
                let cursor = fresh.cursor.clone();
                fresh
                    .add(cursor.as_deref(), &value)
                    .map_err(|_| "tool_list_changed")?;
                if let Some(next) = &fresh.cursor {
                    safe::literal(next, mask)?;
                    return Ok(request(
                        "tools/list",
                        json!({"cursor":next}),
                        Step::Refresh {
                            grant,
                            fresh,
                            headers,
                        },
                    ));
                }
                if fresh.entries != self.book.entries
                    || grant.definition != *self.tool(&grant.name, mask)?
                {
                    return Err("tool_list_changed");
                }
                let arguments = safe::arguments(&grant.arguments, mask)?;
                Ok(request(
                    "tools/call",
                    json!({"name":grant.name,"arguments":arguments}),
                    Step::Call,
                ))
            }
            Step::Call => {
                if !value["content"]
                    .as_array()
                    .is_some_and(|a| a.iter().all(Value::is_object))
                    || value.get("isError").is_some_and(|v| !v.is_boolean())
                {
                    return Err("view_protocol");
                }
                self.result(value, mask)
            }
        }
    }
}
