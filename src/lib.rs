//! # batch_result
//!
//! A small utility for **batch execution and heuristic evaluation** of
//! independent tasks.
//!
//! This crate is designed for situations where:
//! - Tasks are **independent**
//! - Partial success is meaningful
//! - You want **diagnostics and evaluation**, not fail-fast control flow
//!
//! `batch_result` does **not** model workflows, dependencies, or execution order.

use std::{collections::HashMap, error::Error};

/// Boxed dynamic error type used throughout the crate.
///
/// This allows tasks to return heterogeneous error types while keeping
/// the public API simple.
pub type BoxedDynError = Box<dyn Error + Send + Sync>;

/// Represents the execution status of a single task.
///
/// A task can either:
/// - [`Passed`] with a success value `T`
/// - [`Failed`] with a boxed dynamic error
#[derive(Debug)]
pub enum TaskStatus<T> {
    /// Task completed successfully
    Passed(T),

    /// Task failed with an error
    Failed(BoxedDynError),
}

impl<T> TaskStatus<T> {
    /// Returns `true` if the task succeeded.
    fn is_passed(&self) -> bool {
        matches!(self, TaskStatus::Passed(_))
    }
}

/// Aggregates multiple independent tasks and evaluates their outcomes.
///
/// # Type Parameters
/// - `T`: The success type returned by all tasks.
///
/// # Notes
/// - All tasks **must share the same success type `T`**
/// - Errors are erased into [`BoxedDynError`]
/// - Tasks are **lazy** and will not execute until [`run`] is called
pub struct Outcome<T> {
    tasks: Vec<Task<T>>,
    task_status: HashMap<String, TaskStatus<T>>,
    name_allocator: NameAllocator,
}

impl<T> Outcome<T> {
    /// Creates a new empty [`Outcome`].
    pub fn new() -> Self {
        Self {
            tasks: Vec::new(),
            task_status: HashMap::new(),
            name_allocator: NameAllocator::new(),
        }
    }

    /// Registers a new task.
    ///
    /// # Parameters
    /// - `tname`: Base name of the task
    /// - `f`: A function returning `Result<T, BoxedDynError>`
    ///
    /// If multiple tasks use the same base name, a numeric suffix
    /// is automatically appended to ensure uniqueness.
    ///
    /// Tasks are **not executed immediately**.
    pub fn task<'a>(
        &'a mut self,
        tname: &str,
        f: fn() -> Result<T, BoxedDynError>,
    ) -> &'a mut Self {
        let name = self.name_allocator.alloc(tname);
        let task = Task::new(&name[..], f);
        self.tasks.push(task);
        self
    }

    /// Executes all registered tasks.
    ///
    /// This method must be called before calling [`classify`],
    /// [`map_success`], or [`map_errors`].
    pub fn run(&mut self) -> &Self {
        for single in &self.tasks {
            let result = (single.runnable)();
            match result {
                Ok(t) => {
                    self.task_status
                        .insert(single.name.clone(), TaskStatus::Passed(t));
                }
                Err(e) => {
                    self.task_status
                        .insert(single.name.clone(), TaskStatus::Failed(e));
                }
            }
        }
        self
    }

    /// Classifies the overall outcome based on success ratio.
    ///
    /// See [`OutcomeClass`] for classification thresholds.
    pub fn classify(&self) -> OutcomeClass {
        let mut success_count = 0usize;
        let mut failure_count = 0usize;

        for (_, status) in &self.task_status {
            if status.is_passed() {
                success_count += 1;
            } else {
                failure_count += 1;
            }
        }

        let total = success_count + failure_count;
        if total == 0 {
            return OutcomeClass::Empty;
        }

        let success_rate = success_count * 100 / total;

        match success_rate {
            100 => OutcomeClass::Perfect,
            75..=99 => OutcomeClass::Excellent,
            50..=74 => OutcomeClass::Good,
            25..=49 => OutcomeClass::Partial,
            1..=24 => OutcomeClass::Poor,
            0 => OutcomeClass::CompleteFailure,
            _ => OutcomeClass::Empty, // logically unreachable
        }
    }

    /// Returns a map of successful task results.
    ///
    /// Requires `T: Clone` because values are copied out.
    pub fn map_success(&self) -> HashMap<String, T>
    where
        T: Clone,
    {
        let mut hm = HashMap::new();
        for (name, status) in &self.task_status {
            if let TaskStatus::Passed(t) = status {
                hm.insert(name.clone(), t.clone());
            }
        }
        hm
    }

    /// Returns a map of task errors.
    ///
    /// Errors are returned by reference to avoid cloning.
    pub fn map_errors(&self) -> HashMap<String, &BoxedDynError> {
        let mut hm = HashMap::new();
        for (name, status) in &self.task_status {
            if let TaskStatus::Failed(e) = status {
                hm.insert(name.clone(), e);
            }
        }
        hm
    }

    /// Returns a reference to all task results.
    ///
    /// Useful for custom inspection or reporting.
    pub fn results_as_ref(&self) -> &HashMap<String, TaskStatus<T>> {
        &self.task_status
    }
}

impl<T> Default for Outcome<T> {
    fn default() -> Self {
        Self::new()
    }
}

/// Classification of a completed batch outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OutcomeClass {
    /// All tasks succeeded (100%)
    Perfect,

    /// Most tasks succeeded (> 75%)
    Excellent,

    /// Good success rate (50–75%)
    Good,

    /// Partial success (25–50%)
    Partial,

    /// Mostly failures (< 25%)
    Poor,

    /// All tasks failed (0%)
    CompleteFailure,

    /// No tasks were executed
    Empty,
}

struct Task<U> {
    name: String,
    runnable: fn() -> Result<U, BoxedDynError>,
}

impl<U> Task<U> {
    fn new(name: &str, run: fn() -> Result<U, BoxedDynError>) -> Self {
        Task {
            name: name.to_string(),
            runnable: run,
        }
    }
}

struct NameAllocator {
    counters: HashMap<String, u32>,
}

impl NameAllocator {
    fn new() -> Self {
        NameAllocator {
            counters: HashMap::new(),
        }
    }

    /// Allocates a unique task name from a base string.
    ///
    /// Example:
    /// - `"task"` → `"task"`
    /// - `"task"` → `"task1"`
    /// - `"task"` → `"task2"`
    fn alloc(&mut self, base: &str) -> String {
        let counter = self.counters.entry(base.to_string()).or_insert(0);
        let name = if *counter == 0 {
            base.to_string()
        } else {
            format!("{base}{counter}")
        };
        *counter += 1;
        name
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn perfect_batch() {
        let mut batch = Outcome::new();
        batch
            .task("A", || parse_i32("12"))
            .task("B", || parse_i32("10"))
            .run();

        assert_eq!(batch.classify(), OutcomeClass::Perfect);

        let results = batch.map_success();
        assert_eq!(results.get("A"), Some(&12));
    }

    #[test]
    fn good_batch() {
        let mut batch = Outcome::new();
        batch
            .task("A", || parse_i32("12"))
            .task("B", || parse_i32("10"))
            .task("C", || parse_i32("Not Number"))
            .run();

        assert_eq!(batch.classify(), OutcomeClass::Good);

        let errors = batch.map_errors();
        assert!(errors.contains_key("C"));
    }

    fn parse_i32(value: &str) -> Result<i32, BoxedDynError> {
        Ok(value.parse::<i32>()?)
    }
}
