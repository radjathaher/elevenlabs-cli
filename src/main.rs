mod command_tree;

use anyhow::{Context, Result, anyhow};
use clap::{Arg, ArgAction, Command};
use command_tree::{ArgDef, CommandTree, Operation};
use reqwest::blocking::{Client, multipart};
use serde_json::{Map, Value, json};
use std::{
    env, fs,
    io::{self, Write},
    path::PathBuf,
};

const DEFAULT_BASE_URL: &str = "https://api.elevenlabs.io";
const DEFAULT_VOICE_ID: &str = "JBFqnCBsd6RMkjVDRZzb";

fn main() {
    if let Err(err) = run() {
        eprintln!("error: {err:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let tree = command_tree::load_command_tree();
    let cli = build_cli(&tree);
    let matches = cli.get_matches();

    if let Some(matches) = matches.subcommand_matches("list") {
        return handle_list(&tree, matches);
    }
    if let Some(matches) = matches.subcommand_matches("describe") {
        return handle_describe(&tree, matches);
    }
    if let Some(matches) = matches.subcommand_matches("tree") {
        return handle_tree(&tree, matches);
    }

    let base_url = matches
        .get_one::<String>("base-url")
        .cloned()
        .or_else(|| env::var("ELEVENLABS_API_URL").ok())
        .unwrap_or_else(|| {
            if tree.endpoint.is_empty() {
                DEFAULT_BASE_URL.to_string()
            } else {
                tree.endpoint.clone()
            }
        });
    let api_key = read_secret("ELEVENLABS_API_KEY")?;
    let client = Client::builder()
        .user_agent(concat!("elevenlabs-cli/", env!("CARGO_PKG_VERSION")))
        .build()
        .context("build http client")?;

    if let Some(tts) = matches.subcommand_matches("tts") {
        return handle_tts(&client, &base_url, &api_key, tts);
    }

    let stdout_binary = matches.get_flag("stdout-binary");
    let pretty = matches.get_flag("pretty");
    let raw = matches.get_flag("raw");
    let out = matches.get_one::<String>("out").map(PathBuf::from);

    let (res_name, res_matches) = matches
        .subcommand()
        .ok_or_else(|| anyhow!("resource required"))?;
    let (op_name, op_matches) = res_matches
        .subcommand()
        .ok_or_else(|| anyhow!("operation required"))?;
    let op = find_op(&tree, res_name, op_name)
        .ok_or_else(|| anyhow!("unknown command {res_name} {op_name}"))?;

    let options = CallOptions {
        out,
        stdout_binary,
        pretty,
        raw,
    };
    call_operation(&client, &base_url, &api_key, op, op_matches, options)
}

fn build_cli(tree: &CommandTree) -> Command {
    let mut cmd = Command::new("elevenlabs")
        .version(env!("CARGO_PKG_VERSION"))
        .about("ElevenLabs API CLI")
        .subcommand_required(true)
        .arg_required_else_help(true)
        .arg(
            Arg::new("base-url")
                .long("base-url")
                .global(true)
                .value_name("URL")
                .help("API base URL"),
        )
        .arg(
            Arg::new("pretty")
                .long("pretty")
                .global(true)
                .action(ArgAction::SetTrue)
                .help("Pretty-print JSON output"),
        )
        .arg(
            Arg::new("raw")
                .long("raw")
                .global(true)
                .action(ArgAction::SetTrue)
                .help("Return full JSON response"),
        )
        .arg(
            Arg::new("out")
                .long("out")
                .short('o')
                .global(true)
                .value_name("PATH")
                .help("Write response body to file"),
        )
        .arg(
            Arg::new("stdout-binary")
                .long("stdout-binary")
                .global(true)
                .action(ArgAction::SetTrue)
                .help("Allow binary responses on stdout"),
        );

    cmd = cmd.subcommand(
        Command::new("list")
            .about("List resources and operations")
            .arg(Arg::new("json").long("json").action(ArgAction::SetTrue)),
    );
    cmd = cmd.subcommand(
        Command::new("describe")
            .about("Describe an operation")
            .arg(Arg::new("resource").required(true))
            .arg(Arg::new("op").required(true))
            .arg(Arg::new("json").long("json").action(ArgAction::SetTrue)),
    );
    cmd = cmd.subcommand(
        Command::new("tree")
            .about("Show full command tree")
            .arg(Arg::new("json").long("json").action(ArgAction::SetTrue)),
    );
    cmd = cmd.subcommand(
        Command::new("tts")
            .about("Create speech with ElevenLabs Text to Speech")
            .arg(
                Arg::new("text")
                    .long("text")
                    .required(true)
                    .value_name("TEXT"),
            )
            .arg(
                Arg::new("voice-id")
                    .long("voice-id")
                    .default_value(DEFAULT_VOICE_ID)
                    .value_name("VOICE_ID"),
            )
            .arg(
                Arg::new("model-id")
                    .long("model-id")
                    .default_value("eleven_v3")
                    .value_name("MODEL_ID"),
            )
            .arg(
                Arg::new("output-format")
                    .long("output-format")
                    .default_value("mp3_44100_128")
                    .value_name("FORMAT"),
            ),
    );

    for resource in &tree.resources {
        let mut res_cmd = Command::new(resource.name.clone())
            .about(resource.name.clone())
            .subcommand_required(true)
            .arg_required_else_help(true);
        for op in &resource.ops {
            let mut op_cmd = Command::new(op.name.clone()).about(
                op.summary
                    .clone()
                    .unwrap_or_else(|| format!("{} {}", op.method, op.path)),
            );
            for arg in &op.args {
                op_cmd = op_cmd.arg(build_arg(arg));
            }
            res_cmd = res_cmd.subcommand(op_cmd);
        }
        cmd = cmd.subcommand(res_cmd);
    }

    cmd
}

fn build_arg(arg: &ArgDef) -> Arg {
    let mut arg_def = Arg::new(arg.name.clone())
        .long(arg.flag.clone())
        .value_name(arg.kind.clone())
        .action(if arg.kind == "array" {
            ArgAction::Append
        } else {
            ArgAction::Set
        });
    if let Some(desc) = &arg.description {
        arg_def = arg_def.help(desc.clone());
    }
    arg_def
}

struct CallOptions {
    out: Option<PathBuf>,
    stdout_binary: bool,
    pretty: bool,
    raw: bool,
}

fn call_operation(
    client: &Client,
    base_url: &str,
    api_key: &str,
    op: &Operation,
    matches: &clap::ArgMatches,
    options: CallOptions,
) -> Result<()> {
    let mut path = op.path.clone();
    let mut query: Vec<(String, String)> = Vec::new();
    let mut body = Map::new();
    let mut form: Option<multipart::Form> = None;

    for arg in &op.args {
        let values = get_values(matches, arg);
        if arg.required && values.is_empty() {
            return Err(anyhow!("missing required --{}", arg.flag));
        }
        if values.is_empty() {
            continue;
        }
        match arg.source.as_str() {
            "path" => {
                path = path.replace(&format!("{{{}}}", arg.name), &values[0]);
            }
            "query" => {
                for value in values {
                    query.push((arg.name.clone(), value));
                }
            }
            "form" => {
                let mut f = form.take().unwrap_or_default();
                if arg.kind == "binary" || arg.name == "file" {
                    f = f.part(
                        arg.name.clone(),
                        multipart::Part::file(&values[0])
                            .with_context(|| format!("read file for --{}", arg.flag))?,
                    );
                } else {
                    for value in values {
                        f = f.text(arg.name.clone(), value);
                    }
                }
                form = Some(f);
            }
            _ => {
                body.insert(arg.name.clone(), parse_jsonish(arg, &values)?);
            }
        }
    }

    let url = join_url(base_url, &path);
    let method = op
        .method
        .parse()
        .with_context(|| format!("invalid method {}", op.method))?;
    let mut req = client
        .request(method, url)
        .header("xi-api-key", api_key)
        .header(
            "accept",
            if op.response_binary {
                "application/octet-stream"
            } else {
                "application/json"
            },
        );
    if !query.is_empty() {
        req = req.query(&query);
    }
    if let Some(form) = form {
        req = req.multipart(form);
    } else if op.content_type.as_deref() == Some("application/json") || !body.is_empty() {
        req = req
            .header("content-type", "application/json")
            .json(&Value::Object(body));
    }

    let resp = req.send().context("send ElevenLabs request")?;
    let status = resp.status();
    let bytes = resp.bytes().context("read response")?;
    if !status.is_success() {
        return Err(anyhow!(
            "http {}: {}",
            status,
            String::from_utf8_lossy(&bytes)
        ));
    }

    if op.response_binary {
        write_bytes(bytes.as_ref(), options.out, options.stdout_binary)
    } else if let Some(out) = options.out {
        fs::write(&out, &bytes).with_context(|| format!("write {}", out.display()))
    } else {
        let value: Value = serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| json!({ "body": String::from_utf8_lossy(&bytes) }));
        let output = if options.raw {
            value.clone()
        } else {
            value.get("data").cloned().unwrap_or(value)
        };
        if options.pretty {
            write_stdout_line(&serde_json::to_string_pretty(&output)?)
        } else {
            write_stdout_line(&serde_json::to_string(&output)?)
        }
    }
}

fn handle_tts(
    client: &Client,
    base_url: &str,
    api_key: &str,
    matches: &clap::ArgMatches,
) -> Result<()> {
    let text = matches
        .get_one::<String>("text")
        .context("--text required")?;
    let voice_id = matches
        .get_one::<String>("voice-id")
        .context("--voice-id required")?;
    let model_id = matches
        .get_one::<String>("model-id")
        .context("--model-id required")?;
    let output_format = matches
        .get_one::<String>("output-format")
        .context("--output-format required")?;
    let out = matches.get_one::<String>("out").map(PathBuf::from);
    let stdout_binary = matches.get_flag("stdout-binary");

    let url = join_url(base_url, &format!("/v1/text-to-speech/{voice_id}"));
    let resp = client
        .post(url)
        .header("xi-api-key", api_key)
        .header("accept", "application/octet-stream")
        .query(&[("output_format", output_format)])
        .json(&json!({"text": text, "model_id": model_id}))
        .send()
        .context("send ElevenLabs TTS request")?;
    let status = resp.status();
    let bytes = resp.bytes().context("read response")?;
    if !status.is_success() {
        return Err(anyhow!(
            "http {}: {}",
            status,
            String::from_utf8_lossy(&bytes)
        ));
    }
    write_bytes(bytes.as_ref(), out, stdout_binary)
}

fn get_values(matches: &clap::ArgMatches, arg: &ArgDef) -> Vec<String> {
    if arg.kind == "array" {
        matches
            .get_many::<String>(&arg.name)
            .map(|v| v.cloned().collect())
            .unwrap_or_default()
    } else {
        matches
            .get_one::<String>(&arg.name)
            .map(|v| vec![v.clone()])
            .unwrap_or_default()
    }
}

fn parse_jsonish(arg: &ArgDef, values: &[String]) -> Result<Value> {
    if arg.kind == "array" && values.len() > 1 {
        return Ok(Value::Array(
            values.iter().map(|v| parse_scalar(v)).collect(),
        ));
    }
    let value = values.first().cloned().unwrap_or_default();
    let value = if let Some(path) = value.strip_prefix('@') {
        fs::read_to_string(path).with_context(|| format!("read {path}"))?
    } else {
        value
    };
    if matches!(arg.kind.as_str(), "object" | "array" | "json") {
        return serde_json::from_str(&value)
            .with_context(|| format!("parse JSON for --{}", arg.flag));
    }
    Ok(parse_scalar(&value))
}

fn parse_scalar(value: &str) -> Value {
    if value.eq_ignore_ascii_case("true") {
        return Value::Bool(true);
    }
    if value.eq_ignore_ascii_case("false") {
        return Value::Bool(false);
    }
    if let Ok(n) = value.parse::<i64>() {
        return Value::Number(n.into());
    }
    if let Ok(n) = value.parse::<f64>()
        && let Some(n) = serde_json::Number::from_f64(n)
    {
        return Value::Number(n);
    }
    Value::String(value.to_string())
}

fn write_bytes(bytes: &[u8], out: Option<PathBuf>, stdout_binary: bool) -> Result<()> {
    if let Some(out) = out {
        fs::write(&out, bytes).with_context(|| format!("write {}", out.display()))
    } else if stdout_binary {
        io::stdout().lock().write_all(bytes).context("write stdout")
    } else {
        Err(anyhow!(
            "binary response requires --out PATH or --stdout-binary"
        ))
    }
}

fn handle_list(tree: &CommandTree, matches: &clap::ArgMatches) -> Result<()> {
    if matches.get_flag("json") {
        let out: Vec<_> = tree.resources.iter().map(|r| json!({"resource": r.name, "ops": r.ops.iter().map(|o| &o.name).collect::<Vec<_>>() })).collect();
        return write_stdout_line(&serde_json::to_string_pretty(&out)?);
    }
    for res in &tree.resources {
        write_stdout_line(&res.name)?;
        for op in &res.ops {
            write_stdout_line(&format!("  {}", op.name))?;
        }
    }
    Ok(())
}

fn handle_describe(tree: &CommandTree, matches: &clap::ArgMatches) -> Result<()> {
    let resource = matches
        .get_one::<String>("resource")
        .context("resource required")?;
    let op_name = matches
        .get_one::<String>("op")
        .context("operation required")?;
    let op = find_op(tree, resource, op_name)
        .ok_or_else(|| anyhow!("unknown command {resource} {op_name}"))?;
    if matches.get_flag("json") {
        return write_stdout_line(&serde_json::to_string_pretty(op)?);
    }
    write_stdout_line(&format!("{} {}", resource, op.name))?;
    write_stdout_line(&format!("  method: {} {}", op.method, op.path))?;
    if let Some(summary) = &op.summary {
        write_stdout_line(&format!("  summary: {}", summary.trim()))?;
    }
    if !op.args.is_empty() {
        write_stdout_line("  args:")?;
        for arg in &op.args {
            let req = if arg.required { " (required)" } else { "" };
            write_stdout_line(&format!(
                "    --{}  {} {}{}",
                arg.flag, arg.source, arg.kind, req
            ))?;
        }
    }
    Ok(())
}

fn handle_tree(tree: &CommandTree, matches: &clap::ArgMatches) -> Result<()> {
    if matches.get_flag("json") {
        write_stdout_line(&serde_json::to_string_pretty(tree)?)
    } else {
        write_stdout_line("Run with --json for machine-readable output.")
    }
}

fn find_op<'a>(tree: &'a CommandTree, res: &str, op: &str) -> Option<&'a Operation> {
    tree.resources
        .iter()
        .find(|r| r.name == res)
        .and_then(|r| r.ops.iter().find(|o| o.name == op))
}

fn read_secret(name: &str) -> Result<String> {
    if let Ok(value) = env::var(name) {
        let trimmed = value.trim().to_string();
        if !trimmed.is_empty() {
            return Ok(trimmed);
        }
    }
    let path = format!("/run/secrets/{name}");
    if let Ok(value) = fs::read_to_string(&path) {
        let trimmed = value.trim().to_string();
        if !trimmed.is_empty() {
            return Ok(trimmed);
        }
    }
    Err(anyhow!(
        "{name} missing; export it or provide /run/secrets/{name}"
    ))
}

fn join_url(base: &str, path: &str) -> String {
    format!(
        "{}/{}",
        base.trim_end_matches('/'),
        path.trim_start_matches('/')
    )
}

fn write_stdout_line(value: &str) -> Result<()> {
    let mut out = io::stdout().lock();
    out.write_all(value.as_bytes())?;
    out.write_all(b"\n")?;
    Ok(())
}
