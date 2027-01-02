use base64::{engine::general_purpose::STANDARD, Engine};
use minisign_verify::{PublicKey, Signature};
use std::{env, error::Error, fs};

// 与旧版更新客户端使用相同的公钥、签名封装和验证库。
const PUBLIC_KEY: &str = "RWTAKl0Rb+PViutAHw0hfx/STmQEQMPwyoF1isw8ahQ/FXYHYdw6sW4S";

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = env::args_os().skip(1);
    let installer = fs::read(args.next().ok_or("missing installer")?)?;
    let signature = fs::read_to_string(args.next().ok_or("missing signature")?)?;
    let decoded = String::from_utf8(STANDARD.decode(signature.trim())?)?;
    let signature = Signature::decode(&decoded)?;
    PublicKey::from_base64(PUBLIC_KEY)?.verify(&installer, &signature, true)?;
    Ok(())
}
