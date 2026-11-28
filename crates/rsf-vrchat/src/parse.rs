//! VRChat's avatar descriptions: the OSCQuery `/avatar` tree and the
//! avatar config files in `LocalLow\VRChat\VRChat\OSC`. Pure parsing.

use rsf_core::avatar::{Avatar, AvatarParam, ParamType};
use serde_json::Value;

fn osc_type(t: &str) -> Option<ParamType> {
    match t {
        "f" | "Float" => Some(ParamType::Float),
        "T" | "F" | "Bool" => Some(ParamType::Bool),
        "i" | "Int" => Some(ParamType::Int),
        _ => None,
    }
}

/// Every leaf with a TYPE under `node`, depth first.
fn leaves(node: &Value, out: &mut Vec<AvatarParam>) {
    if let Some(c) = node["CONTENTS"].as_object() {
        for child in c.values() {
            leaves(child, out);
        }
    } else if let (Some(path), Some(ty)) = (
        node["FULL_PATH"].as_str(),
        node["TYPE"].as_str().and_then(osc_type),
    ) {
        out.push(AvatarParam {
            address: path.to_string(),
            ty,
        });
    }
}

fn first_value(node: &Value) -> Option<&Value> {
    node["VALUE"].as_array()?.first()
}

/// The id in VRChat's `/avatar/change` node.
pub fn avatar_change_id(json: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let id = v.get("VALUE")?.get(0)?.as_str()?;
    id.starts_with("avtr_").then(|| id.to_owned())
}

/// The OSCQuery `/avatar` node (GET http://<vrchat>/avatar).
pub fn oscquery_avatar(json: &str) -> Option<Avatar> {
    let root: Value = serde_json::from_str(json).ok()?;
    let c = root["CONTENTS"].as_object()?;
    let params_node = c.get("parameters")?;
    let mut params = Vec::new();
    leaves(params_node, &mut params);
    Some(Avatar {
        id: c
            .get("change")
            .and_then(first_value)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        name: c
            .get("name")
            .and_then(first_value)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        full_face_tracking: c
            .get("avatarfullfacetracking")
            .and_then(first_value)
            .and_then(Value::as_bool)
            .unwrap_or(false),
        params,
    })
}

/// An avatar config file (`OSC\usr_*\Avatars\<id>.json`).
pub fn config_file(json: &str) -> Option<Avatar> {
    // VRChat writes these with a UTF-8 BOM.
    let v: Value = serde_json::from_str(json.trim_start_matches('\u{feff}')).ok()?;
    let params = v["parameters"]
        .as_array()?
        .iter()
        .filter_map(|p| {
            let input = &p["input"];
            Some(AvatarParam {
                address: input["address"].as_str()?.to_string(),
                ty: osc_type(input["type"].as_str()?)?,
            })
        })
        .collect();
    Some(Avatar {
        id: v["id"].as_str()?.to_string(),
        name: v["name"].as_str().unwrap_or("").to_string(),
        full_face_tracking: v["fullFaceTracking"].as_bool().unwrap_or(false),
        params,
    })
}

/// Our OSCQuery host info: where VRChat should send OSC.
pub fn host_info(name: &str, osc_port: u16) -> String {
    serde_json::json!({
        "NAME": name,
        "EXTENSIONS": {"ACCESS": true, "CLIPMODE": false, "RANGE": true, "TYPE": true, "VALUE": true},
        "OSC_IP": "127.0.0.1",
        "OSC_PORT": osc_port,
        "OSC_TRANSPORT": "UDP",
    })
    .to_string()
}

/// Our OSCQuery tree: we want `/avatar/change` (and so get avatar
/// parameters such as AFK).
pub fn root_node() -> String {
    serde_json::json!({
        "FULL_PATH": "/", "ACCESS": 0,
        "CONTENTS": {"avatar": {
            "FULL_PATH": "/avatar", "ACCESS": 0,
            "CONTENTS": {"change": {"FULL_PATH": "/avatar/change", "ACCESS": 2, "TYPE": "s"}}
        }}
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const OSCQ: &str = r#"{"FULL_PATH":"/avatar","ACCESS":0,"CONTENTS":{
        "change":{"FULL_PATH":"/avatar/change","ACCESS":3,"TYPE":"s","VALUE":["avtr_123"]},
        "avatarfullfacetracking":{"FULL_PATH":"/avatar/avatarfullfacetracking","ACCESS":1,"TYPE":"T","VALUE":[false]},
        "parameters":{"FULL_PATH":"/avatar/parameters","ACCESS":0,"CONTENTS":{
            "FT":{"FULL_PATH":"/avatar/parameters/FT","ACCESS":0,"CONTENTS":{
                "v2":{"FULL_PATH":"/avatar/parameters/FT/v2","ACCESS":0,"CONTENTS":{
                    "EyeLeftX":{"FULL_PATH":"/avatar/parameters/FT/v2/EyeLeftX","ACCESS":3,"TYPE":"f","VALUE":[0.0]},
                    "EyeLid1":{"FULL_PATH":"/avatar/parameters/FT/v2/EyeLid1","ACCESS":3,"TYPE":"T","VALUE":[false]}}}}},
            "AFK":{"FULL_PATH":"/avatar/parameters/AFK","ACCESS":1,"TYPE":"T","VALUE":[false]},
            "Gesture":{"FULL_PATH":"/avatar/parameters/Gesture","ACCESS":1,"TYPE":"i","VALUE":[0]}}}}}"#;

    #[test]
    fn reads_the_oscquery_tree() {
        let a = oscquery_avatar(OSCQ).unwrap();
        assert_eq!(a.id, "avtr_123");
        assert!(!a.full_face_tracking);
        let mut got: Vec<(String, ParamType)> =
            a.params.into_iter().map(|p| (p.address, p.ty)).collect();
        got.sort_by(|x, y| x.0.cmp(&y.0));
        assert_eq!(
            got,
            vec![
                ("/avatar/parameters/AFK".into(), ParamType::Bool),
                ("/avatar/parameters/FT/v2/EyeLeftX".into(), ParamType::Float),
                ("/avatar/parameters/FT/v2/EyeLid1".into(), ParamType::Bool),
                ("/avatar/parameters/Gesture".into(), ParamType::Int),
            ]
        );
        assert!(oscquery_avatar("{}").is_none());
        assert!(oscquery_avatar("nope").is_none());
    }

    #[test]
    fn reads_avatar_config_files() {
        let json = "\u{feff}{\"id\":\"avtr_9\",\"name\":\"Cat\",\"fullFaceTracking\":true,\"parameters\":[\
            {\"name\":\"FT/v2/EyeX\",\"input\":{\"address\":\"/avatar/parameters/FT/v2/EyeX\",\"type\":\"Float\"},\"output\":{\"address\":\"/avatar/parameters/FT/v2/EyeX\",\"type\":\"Float\"}},\
            {\"name\":\"VelocityX\",\"output\":{\"address\":\"/avatar/parameters/VelocityX\",\"type\":\"Float\"}}]}";
        let a = config_file(json).unwrap();
        assert_eq!(
            (a.id.as_str(), a.name.as_str(), a.full_face_tracking),
            ("avtr_9", "Cat", true)
        );
        assert_eq!(
            a.params,
            vec![AvatarParam {
                address: "/avatar/parameters/FT/v2/EyeX".into(),
                ty: ParamType::Float
            }],
            "output-only params skipped"
        );
    }

    #[test]
    fn our_oscquery_answers_are_valid_json() {
        let h: Value = serde_json::from_str(&host_info("RSFT-abc", 50123)).unwrap();
        assert_eq!(h["OSC_PORT"], 50123);
        let r: Value = serde_json::from_str(&root_node()).unwrap();
        assert_eq!(r["CONTENTS"]["avatar"]["CONTENTS"]["change"]["TYPE"], "s");
    }

    #[test]
    fn avatar_change_id_reads_vrchats_node() {
        let j = r#"{"DESCRIPTION":"Avatar ID","FULL_PATH":"/avatar/change","ACCESS":3,"TYPE":"s","VALUE":["avtr_ec3023af-d967-4e61-986b-fa1a7e5ae3c3"]}"#;
        assert_eq!(
            avatar_change_id(j).as_deref(),
            Some("avtr_ec3023af-d967-4e61-986b-fa1a7e5ae3c3")
        );
        assert_eq!(avatar_change_id(r#"{"VALUE":[""]}"#), None);
        assert_eq!(avatar_change_id("404"), None);
    }
}
