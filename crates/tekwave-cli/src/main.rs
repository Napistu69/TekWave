fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (code, text) = tekwave_cli::cli::run(&args, tekwave_cli::LINKED_CRATES);
    if code == 0 {
        println!("{text}");
    } else {
        eprintln!("{text}");
    }
    std::process::exit(code);
}
