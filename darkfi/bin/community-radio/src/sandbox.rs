use crate::process::{FileOutput, ProcessError, ProcessOutput, ProcessRunner};
use std::{
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
};

const BWRAP_BIN: &str = "/usr/bin/bwrap";

enum Network {
    Offline,
    Online { certificate_bundle: PathBuf },
}

pub struct Sandbox {
    runner: ProcessRunner,
    network: Network,
}

impl Sandbox {
    pub fn new(runner: ProcessRunner) -> Self {
        Self { runner, network: Network::Offline }
    }

    pub fn online(runner: ProcessRunner, certificate_bundle: &Path) -> Self {
        Self {
            runner,
            network: Network::Online { certificate_bundle: certificate_bundle.to_path_buf() },
        }
    }

    pub fn run(&self, executable: &Path, args: &[&str]) -> Result<ProcessOutput, ProcessError> {
        let sandbox_args = self.arguments(executable, args)?;

        self.runner.run(Path::new(BWRAP_BIN), &sandbox_args)
    }

    pub fn run_to_file(
        &self,
        executable: &Path,
        args: &[&str],
        destination: &Path,
        limit: u64,
    ) -> Result<FileOutput, ProcessError> {
        let sandbox_args = self.arguments(executable, args)?;

        self.runner.run_to_file(Path::new(BWRAP_BIN), &sandbox_args, destination, limit)
    }

    fn arguments<'a>(
        &'a self,
        executable: &'a Path,
        args: &[&'a str],
    ) -> Result<Vec<&'a str>, ProcessError> {
        if !executable.is_absolute() || !executable.starts_with("/usr/bin") {
            return Err(ProcessError::InvalidExecutable)
        }

        let executable = executable.to_str().ok_or(ProcessError::InvalidExecutable)?;

        let mut sandbox_args = vec!["--unshare-all"];

        if matches!(&self.network, Network::Online { .. }) {
            sandbox_args.push("--share-net");
        }

        sandbox_args.extend_from_slice(&[
            "--die-with-parent",
            "--new-session",
            "--cap-drop",
            "ALL",
            "--clearenv",
            "--ro-bind",
            "/usr",
            "/usr",
            "--symlink",
            "usr/lib",
            "/lib",
            "--symlink",
            "usr/lib",
            "/lib64",
            "--symlink",
            "usr/bin",
            "/bin",
            "--proc",
            "/proc",
            "--dev",
            "/dev",
            "--size",
            "67108864",
            "--tmpfs",
            "/tmp",
            "--dir",
            "/home",
            "--dir",
            "/work",
            "--setenv",
            "PATH",
            "/usr/bin:/bin",
            "--setenv",
            "HOME",
            "/tmp",
            "--setenv",
            "TMPDIR",
            "/tmp",
            "--setenv",
            "LANG",
            "C.UTF-8",
            "--setenv",
            "LC_ALL",
            "C.UTF-8",
        ]);

        if let Network::Online { certificate_bundle } = &self.network {
            if !certificate_bundle.is_absolute() || !certificate_bundle.is_file() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "Invalid TLS certificate bundle",
                )
                .into())
            }

            let certificate_bundle = certificate_bundle.to_str().ok_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "Invalid TLS certificate bundle path",
                )
            })?;

            sandbox_args.extend_from_slice(&[
                "--dir",
                "/etc",
                "--ro-bind",
                "/etc/resolv.conf",
                "/etc/resolv.conf",
                "--ro-bind",
                certificate_bundle,
                "/etc/ssl/cert.pem",
                "--setenv",
                "SSL_CERT_FILE",
                "/etc/ssl/cert.pem",
                "--ro-bind",
                "/usr/local/bin/community-radio-landlock",
                "/usr/local/bin/community-radio-landlock",
            ]);
        }

        sandbox_args.extend_from_slice(&["--chdir", "/tmp", "--"]);

        if matches!(&self.network, Network::Online { .. }) {
            sandbox_args.push("/usr/local/bin/community-radio-landlock");
        }

        sandbox_args.push(executable);
        sandbox_args.extend_from_slice(args);

        Ok(sandbox_args)
    }
}

pub const INPUT_PATH: &str = "/work/input";

impl Sandbox {
    pub fn run_with_input(
        &self,
        executable: &Path,
        args: &[&str],
        input: &Path,
    ) -> Result<ProcessOutput, ProcessError> {
        let sandbox_args = self.input_arguments(executable, args, input)?;

        self.runner.run(Path::new(BWRAP_BIN), &sandbox_args)
    }

    pub fn run_with_input_to_file(
        &self,
        executable: &Path,
        args: &[&str],
        input: &Path,
        destination: &Path,
        limit: u64,
    ) -> Result<FileOutput, ProcessError> {
        let sandbox_args = self.input_arguments(executable, args, input)?;

        self.runner.run_to_file(Path::new(BWRAP_BIN), &sandbox_args, destination, limit)
    }

    fn input_arguments<'a>(
        &'a self,
        executable: &'a Path,
        args: &[&'a str],
        input: &'a Path,
    ) -> Result<Vec<&'a str>, ProcessError> {
        if !matches!(&self.network, Network::Offline) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "Input files require an offline sandbox",
            )
            .into())
        }

        if !input.is_absolute() || !std::fs::symlink_metadata(input)?.is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "Invalid sandbox input file",
            )
            .into())
        }

        let input = input.to_str().ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::InvalidInput, "Invalid sandbox input path")
        })?;

        let mut sandbox_args = self.arguments(executable, args)?;

        let position = sandbox_args
            .iter()
            .position(|arg| *arg == "--")
            .ok_or(ProcessError::InvalidExecutable)?;

        sandbox_args.splice(position..position, ["--ro-bind", input, INPUT_PATH]);

        Ok(sandbox_args)
    }

    pub(crate) fn spawn_stream(
        &self,
        executable: &Path,
        args: &[&str],
        input: Option<&Path>,
    ) -> Result<Child, ProcessError> {
        if !matches!(&self.network, Network::Offline) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "Streaming requires an offline sandbox",
            )
            .into())
        }

        let sandbox_args = match input {
            Some(path) => self.input_arguments(executable, args, path)?,

            None => self.arguments(executable, args)?,
        };

        let child = Command::new(BWRAP_BIN)
            .args(sandbox_args)
            .env_clear()
            .stdin(if input.is_some() { Stdio::null() } else { Stdio::piped() })
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;

        Ok(child)
    }

    pub fn run_with_two_inputs_to_file(
        &self,
        executable: &Path,
        args: &[&str],
        first: &Path,
        second: &Path,
        destination: &Path,
        limit: u64,
    ) -> Result<FileOutput, ProcessError> {
        if !second.is_absolute() || !std::fs::symlink_metadata(second)?.is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "Invalid second sandbox input file",
            )
            .into())
        }

        let second = second.to_str().ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "Invalid second sandbox input path",
            )
        })?;

        let mut sandbox_args = self.input_arguments(executable, args, first)?;

        let position = sandbox_args
            .iter()
            .position(|arg| *arg == "--")
            .ok_or(ProcessError::InvalidExecutable)?;

        sandbox_args.splice(position..position, ["--ro-bind", second, "/work/second"]);

        self.runner.run_to_file(Path::new(BWRAP_BIN), &sandbox_args, destination, limit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sandbox() -> Sandbox {
        Sandbox::new(ProcessRunner::default())
    }

    #[test]
    fn executes_isolated_command() {
        let output = sandbox().run(Path::new("/usr/bin/printf"), &["%s", "hello radio"]).unwrap();

        assert!(output.status.success());
        assert_eq!(output.stdout, b"hello radio");
    }

    #[test]
    fn rejects_relative_executable() {
        let result = sandbox().run(Path::new("printf"), &[]);

        assert!(matches!(result, Err(ProcessError::InvalidExecutable)));
    }

    #[test]
    fn rejects_executable_outside_system_directory() {
        let result = sandbox().run(Path::new("/tmp/program"), &[]);

        assert!(matches!(result, Err(ProcessError::InvalidExecutable)));
    }

    #[test]
    fn isolates_host_home_directory() {
        let home = std::env::var("HOME").unwrap();

        let output = sandbox().run(Path::new("/usr/bin/test"), &["-e", &home]).unwrap();

        assert_eq!(output.status.code(), Some(1));
    }

    #[test]
    fn isolates_host_configuration() {
        let output = sandbox().run(Path::new("/usr/bin/test"), &["-e", "/etc/passwd"]).unwrap();

        assert_eq!(output.status.code(), Some(1));
    }

    #[test]
    fn provides_temporary_directory() {
        let output = sandbox().run(Path::new("/usr/bin/touch"), &["/tmp/radio-test"]).unwrap();

        assert!(output.status.success());
    }

    #[test]
    fn isolates_temporary_files_between_runs() {
        let sandbox = sandbox();

        let output = sandbox.run(Path::new("/usr/bin/touch"), &["/tmp/radio-test"]).unwrap();

        assert!(output.status.success());

        let output = sandbox.run(Path::new("/usr/bin/test"), &["-e", "/tmp/radio-test"]).unwrap();

        assert_eq!(output.status.code(), Some(1));
    }

    #[test]
    fn prevents_writing_to_system_directory() {
        let output =
            sandbox().run(Path::new("/usr/bin/touch"), &["/usr/community-radio-test"]).unwrap();

        assert_eq!(output.status.code(), Some(1));

        assert!(String::from_utf8_lossy(&output.stderr).contains("Read-only file system"));
    }

    #[test]
    fn sets_isolated_home_directory() {
        let output = sandbox().run(Path::new("/usr/bin/printenv"), &["HOME"]).unwrap();

        assert!(output.status.success());
        assert_eq!(output.stdout, b"/tmp\n");
    }

    #[test]
    fn sets_isolated_working_directory() {
        let output = sandbox().run(Path::new("/usr/bin/pwd"), &[]).unwrap();

        assert!(output.status.success());
        assert_eq!(output.stdout, b"/tmp\n");
    }

    #[test]
    fn preserves_literal_arguments() {
        let input = "$(echo injected); echo injected";

        let output = sandbox().run(Path::new("/usr/bin/printf"), &["%s", input]).unwrap();

        assert!(output.status.success());
        assert_eq!(output.stdout, input.as_bytes());
    }

    #[test]
    fn creates_separate_network_namespace() {
        let host_namespace = std::fs::read_link("/proc/self/ns/net").unwrap();

        let output = sandbox().run(Path::new("/usr/bin/readlink"), &["/proc/self/ns/net"]).unwrap();

        assert!(output.status.success());

        let sandbox_namespace = String::from_utf8(output.stdout).unwrap();

        assert_ne!(sandbox_namespace.trim(), host_namespace.to_str().unwrap());
    }

    #[test]
    fn disables_network_by_default() {
        let sandbox = sandbox();

        let args = sandbox.arguments(Path::new("/usr/bin/true"), &[]).unwrap();

        assert!(args.contains(&"--unshare-all"));
        assert!(!args.contains(&"--share-net"));
        assert!(!args.contains(&"SSL_CERT_FILE"));
        assert!(!args.contains(&"/etc/resolv.conf"));
    }

    #[test]
    fn enables_network_explicitly() {
        let sandbox = Sandbox::online(ProcessRunner::default(), Path::new("/etc/ssl/cert.pem"));

        let args = sandbox.arguments(Path::new("/usr/bin/true"), &[]).unwrap();

        assert!(args.contains(&"--unshare-all"));
        assert!(args.contains(&"--share-net"));
    }

    #[test]
    fn configures_online_certificate_bundle() {
        let sandbox = Sandbox::online(ProcessRunner::default(), Path::new("/etc/ssl/cert.pem"));

        let args = sandbox.arguments(Path::new("/usr/bin/true"), &[]).unwrap();

        assert!(args
            .windows(3)
            .any(|args| { args == ["--setenv", "SSL_CERT_FILE", "/etc/ssl/cert.pem"] }));

        assert!(args
            .windows(3)
            .any(|args| { args == ["--ro-bind", "/etc/resolv.conf", "/etc/resolv.conf"] }));

        assert!(args
            .windows(3)
            .any(|args| { args == ["--ro-bind", "/etc/ssl/cert.pem", "/etc/ssl/cert.pem"] }));
    }

    #[test]
    fn rejects_missing_certificate_bundle() {
        let sandbox =
            Sandbox::online(ProcessRunner::default(), Path::new("/nonexistent/radio-cert.pem"));

        let result = sandbox.run(Path::new("/usr/bin/true"), &[]);

        assert!(matches!(result, Err(ProcessError::Io(_))));
    }

    #[test]
    fn rejects_relative_certificate_bundle() {
        let sandbox = Sandbox::online(ProcessRunner::default(), Path::new("cert.pem"));

        let result = sandbox.run(Path::new("/usr/bin/true"), &[]);

        assert!(matches!(result, Err(ProcessError::Io(_))));
    }

    #[test]
    fn online_mode_preserves_filesystem_isolation() {
        let sandbox = Sandbox::online(ProcessRunner::default(), Path::new("/etc/ssl/cert.pem"));

        let home = std::env::var("HOME").unwrap();

        let output = sandbox.run(Path::new("/usr/bin/test"), &["-e", &home]).unwrap();

        assert_eq!(output.status.code(), Some(1));
    }

    #[test]
    fn exposes_certificate_bundle_in_online_mode() {
        let sandbox = Sandbox::online(ProcessRunner::default(), Path::new("/etc/ssl/cert.pem"));

        let output = sandbox.run(Path::new("/usr/bin/test"), &["-s", "/etc/ssl/cert.pem"]).unwrap();

        assert!(output.status.success());
    }

    #[test]
    fn restricts_online_tcp_connections() {
        let sandbox = Sandbox::online(ProcessRunner::default(), Path::new("/etc/ssl/cert.pem"));

        let args = sandbox.arguments(Path::new("/usr/bin/true"), &[]).unwrap();

        assert!(args.windows(3).any(|args| {
            args == ["--", "/usr/local/bin/community-radio-landlock", "/usr/bin/true"]
        }));
    }

    #[test]
    fn online_sandbox_blocks_darkirc_connections() {
        let sandbox = Sandbox::online(ProcessRunner::default(), Path::new("/etc/ssl/cert.pem"));

        let output = sandbox
            .run(
                Path::new("/usr/bin/python3"),
                &[
                    "-c",
                    "import socket, errno\n\
                 s = socket.socket()\n\
                 s.settimeout(3)\n\
                 result = s.connect_ex(('127.0.0.1', 6667))\n\
                 assert result == errno.EACCES, result",
                ],
            )
            .unwrap();

        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    }

    #[test]
    fn preserves_offline_sandbox_arguments() {
        let sandbox = sandbox();

        let args = sandbox.arguments(Path::new("/usr/bin/true"), &[]).unwrap();

        assert!(!args.contains(&"/usr/local/bin/community-radio-landlock"));
    }
}
