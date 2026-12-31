//! Command line arguments. Everything else is configured with environment variables.

use std::ffi::OsString;

use thiserror::Error;

pub const HELP: &str = "\
image-converter: LAN内向けの画像変換Webアプリのサーバーです。

使い方:
  引数なしで起動するとサーバーが待ち受けを始めます。
  -h, --help     この説明を表示して終了します
  -V, --version  版を表示して終了します

設定は環境変数で行います。主な変数:
  BIND_ADDR            待ち受けるアドレスとポート
  ALLOWED_HOSTS        アクセスを許可するホスト名 (カンマ区切り)
  TEMP_DIR             一時ファイルを置くディレクトリ
  MAX_CONCURRENT_JOBS  同時に実行する変換の数

詳しくはREADMEを参照してください。";

#[derive(Debug, Eq, PartialEq)]
pub enum Command {
    Serve,
    Help,
    Version,
}

#[derive(Debug, Error, Eq, PartialEq)]
pub enum CliError {
    #[error("不明な引数です: {0:?}")]
    UnknownArgument(OsString),
    #[error("引数は1つまでです")]
    TooManyArguments,
}

/// Parse the arguments that follow the program name.
pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Command, CliError> {
    let mut args = args.into_iter();
    let Some(first) = args.next() else {
        return Ok(Command::Serve);
    };
    if args.next().is_some() {
        return Err(CliError::TooManyArguments);
    }
    match first.to_str() {
        Some("-h" | "--help") => Ok(Command::Help),
        Some("-V" | "--version") => Ok(Command::Version),
        _ => Err(CliError::UnknownArgument(first)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_strs(args: &[&str]) -> Result<Command, CliError> {
        parse(args.iter().map(OsString::from))
    }

    #[test]
    fn accepts_no_argument_help_and_version() {
        assert_eq!(parse_strs(&[]), Ok(Command::Serve));
        for flag in ["-h", "--help"] {
            assert_eq!(parse_strs(&[flag]), Ok(Command::Help), "{flag}");
        }
        for flag in ["-V", "--version"] {
            assert_eq!(parse_strs(&[flag]), Ok(Command::Version), "{flag}");
        }
    }

    #[test]
    fn rejects_unknown_and_multiple_arguments() {
        for argument in ["", "-v", "--Help", "serve", "--version=1"] {
            assert_eq!(
                parse_strs(&[argument]),
                Err(CliError::UnknownArgument(argument.into()))
            );
        }
        assert_eq!(
            parse_strs(&["--help", "--version"]),
            Err(CliError::TooManyArguments)
        );
    }

    #[cfg(unix)]
    #[test]
    fn rejects_non_utf8_argument() {
        use std::os::unix::ffi::OsStringExt;

        let argument = OsString::from_vec(vec![b'-', 0xff]);
        assert_eq!(
            parse([argument.clone()]),
            Err(CliError::UnknownArgument(argument))
        );
    }
}
