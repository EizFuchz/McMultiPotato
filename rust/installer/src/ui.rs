//! Questions and answers on the command line.

use std::io::{self, IsTerminal, Write};

use wifi_bench::Result;

pub fn ask(question: &str) -> Result<String> {
    print!("{question} ");
    io::stdout().flush()?;
    let mut line = String::new();
    if io::stdin().read_line(&mut line)? == 0 {
        return Err("there is no more input".into());
    }
    // Spaces can be part of a Wi-Fi name.
    Ok(line.trim_end_matches(['\r', '\n']).to_owned())
}

/// Asks for something that should not be visible on the screen.
pub fn ask_hidden(question: &str) -> Result<String> {
    if io::stdin().is_terminal() {
        Ok(rpassword::prompt_password(format!("{question} "))?)
    } else {
        ask(question)
    }
}

pub fn confirm(question: &str, default: bool) -> Result<bool> {
    let choices = if default { "[Y/n]" } else { "[y/N]" };
    loop {
        match ask(&format!("{question} {choices}"))?.trim() {
            "" => return Ok(default),
            "y" | "Y" | "yes" => return Ok(true),
            "n" | "N" | "no" => return Ok(false),
            _ => println!("Please answer y or n."),
        }
    }
}

/// Lets the user pick one of several options, and returns its index. Enter picks the first one.
pub fn choose<T: AsRef<str>>(question: &str, options: &[T]) -> Result<usize> {
    println!("\n{question}");
    for (i, option) in options.iter().enumerate() {
        println!("  {}) {}", i + 1, option.as_ref());
    }
    loop {
        let answer = ask(&format!("Number [1-{}, Enter = 1]:", options.len()))?;
        match answer.trim() {
            "" => return Ok(0),
            answer => match answer.parse::<usize>() {
                Ok(number) if (1..=options.len()).contains(&number) => return Ok(number - 1),
                _ => println!("Please enter one of the numbers."),
            },
        }
    }
}

/// Shows how much of something is done, on one line.
pub struct Progress {
    label: &'static str,
    total: usize,
    percent: Option<usize>,
}

impl Progress {
    pub fn new(label: &'static str, total: usize) -> Self {
        Self {
            label,
            total: total.max(1),
            percent: None,
        }
    }

    pub fn show(&mut self, done: usize) {
        let percent = (done * 100 / self.total).min(100);
        if self.percent == Some(percent) {
            return;
        }
        self.percent = Some(percent);
        if io::stdout().is_terminal() {
            print!("\r{}: {percent} %", self.label);
            let _ = io::stdout().flush();
        }
        if percent == 100 {
            println!("\r{}: done ", self.label);
        }
    }
}
