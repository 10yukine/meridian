//! The in-process Java backend, end to end, against a real JDK (JAVA_HOME). One test, because a
//! process gets one JVM and the last step ends it: `System.exit` leaves it stuck for good.
//!
//!     JAVA_HOME=/path/to/jdk cargo test -p horizon-prepare --features in-process-java \
//!         --test in_process_java -- --ignored
#![cfg(feature = "in-process-java")]

use horizon_prepare::java::Jdk;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;
use std::{env, fs};

const SOURCE: &str = r#"
public class T {
    public static void main(String[] a) throws Exception {
        switch (a[0]) {
            case "print" -> { System.out.println("out " + System.getProperty("t.prop") + " " + a[1]); System.err.println("err"); }
            case "boom" -> throw new IllegalStateException("boom");
            case "ctx" -> System.out.println("ctx " + (Thread.currentThread().getContextClassLoader() == T.class.getClassLoader()));
            case "linger" -> new Thread(() -> {
                try { Thread.sleep(800); } catch (InterruptedException e) { }
                System.out.println("late");
            }).start();
            case "exit" -> System.exit(3);
            default -> throw new IllegalArgumentException(a[0]);
        }
    }
}
"#;

fn run(jdk: &Jdk, dir: &Path, args: &[&str]) -> (Result<(), String>, String) {
    let mut all: Vec<String> = vec!["-Xmx1G".into(), "-cp".into(), dir.display().to_string()];
    all.extend(args.iter().map(|a| a.to_string()));
    let log_path = dir.join("run.log");
    let log = fs::File::create(&log_path).unwrap();
    let result = jdk.java(&all, None, &log);
    (result, fs::read_to_string(log_path).unwrap())
}

#[test]
#[ignore = "needs JAVA_HOME and starts a JVM in the test process"]
fn runs_java_mains_in_this_process() {
    let home = PathBuf::from(env::var_os("JAVA_HOME").expect("JAVA_HOME"));
    let dir = env::temp_dir().join(format!("horizon-in-process-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("T.java"), SOURCE).unwrap();
    let javac = Command::new(home.join("bin/javac"))
        .arg("-d")
        .arg(&dir)
        .arg(dir.join("T.java"))
        .status()
        .unwrap();
    assert!(javac.success());
    let jdk = Jdk::in_process(&home);
    assert!(jdk.is_in_process());

    // Output and errors go to the log; -D is set for the run and gone after it.
    let (result, log) = run(&jdk, &dir, &["-Dt.prop=yes", "T", "print", "x"]);
    assert_eq!(result, Ok(()), "{log}");
    assert!(log.contains("out yes x") && log.contains("err"), "{log}");
    let (result, log) = run(&jdk, &dir, &["T", "print", "y"]);
    assert_eq!(result, Ok(()), "{log}");
    assert!(log.contains("out null y"), "{log}");

    // The context class loader is the run's.
    let (result, log) = run(&jdk, &dir, &["T", "ctx"]);
    assert_eq!(result, Ok(()), "{log}");
    assert!(log.contains("ctx true"), "{log}");

    // A thrown exception is the error and its stack trace is in the log.
    let (result, log) = run(&jdk, &dir, &["T", "boom"]);
    let error = result.unwrap_err();
    assert!(error.contains("IllegalStateException: boom"), "{error}");
    assert!(log.contains("at T.main"), "{log}");

    // main returns at once, a non-daemon thread goes on: the call waits for it.
    let started = Instant::now();
    let (result, log) = run(&jdk, &dir, &["T", "linger"]);
    assert_eq!(result, Ok(()), "{log}");
    assert!(
        started.elapsed().as_millis() >= 700 && log.contains("late"),
        "{log}"
    );

    // System.exit is an error, not the end of this process, and the JVM is spent after it.
    let (result, _) = run(&jdk, &dir, &["T", "exit"]);
    let error = result.unwrap_err();
    assert!(error.contains("System.exit(3)"), "{error}");
    let (result, _) = run(&jdk, &dir, &["T", "print", "z"]);
    assert!(result.unwrap_err().contains("System.exit(3)"));
    let _ = fs::remove_dir_all(dir);
}
