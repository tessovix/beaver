//! The activity by weekday and hour in a local time zone.

use std::fmt::Write as _;

use jiff::Timestamp;
use jiff::tz::TimeZone;

use super::render::money;
use super::rows::HourRow;

#[cfg(test)]
mod tests;

/// Monday first.
const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
/// From no activity to the largest cell.
const SCALE: &[u8; 10] = b" .:-=+*#%@";
const BUSIEST: usize = 5;

/// One hour of the week.
#[derive(Debug, Default, Clone, Copy)]
struct Cell {
    requests: u64,
    /// `None` if no request of the cell has a cost.
    cost_usd: Option<f64>,
}

impl Cell {
    fn add(&mut self, requests: u64, cost_usd: Option<f64>) {
        self.requests = self.requests.saturating_add(requests);
        if let Some(cost) = cost_usd {
            self.cost_usd = Some((self.cost_usd.unwrap_or(0.0) + cost).min(f64::MAX));
        }
    }
}

/// 7 weekdays (Monday first) of 24 hours.
type Grid = [[Cell; 24]; 7];

/// Puts each UTC hour in the cell of the local time of its start.
fn grid(hours: &[HourRow], zone: &TimeZone) -> Grid {
    let mut grid = Grid::default();
    for hour in hours {
        // A time outside the range of the calendar has no cell.
        let Some(time) = i64::try_from(hour.start)
            .ok()
            .and_then(|s| Timestamp::from_second(s).ok())
        else {
            continue;
        };
        let local = zone.to_datetime(time);
        let day = usize::try_from(local.weekday().to_monday_zero_offset());
        let clock = usize::try_from(local.hour());
        if let (Ok(day), Ok(clock)) = (day, clock)
            && let Some(cell) = grid.get_mut(day).and_then(|d| d.get_mut(clock))
        {
            cell.add(hour.requests, hour.cost_usd);
        }
    }
    grid
}

/// The character of `value`. A cell with activity is never blank.
fn mark(cell: &Cell, value: f64, largest: f64) -> char {
    if cell.requests == 0 {
        return ' ';
    }
    let steps = SCALE.len() - 1;
    // The cast of a float saturates, and gives 0 for a value that is not a number.
    let step = (value * steps as f64 / largest).ceil() as usize;
    char::from(SCALE[step.clamp(1, steps)])
}

/// Adds the text section. With no hours, it adds nothing.
pub(super) fn section(out: &mut String, hours: &[HourRow], zone: &TimeZone) {
    if hours.is_empty() {
        return;
    }
    let grid = grid(hours, zone);
    let cells = || grid.iter().flatten();
    let by_cost = cells().any(|c| c.cost_usd.is_some());
    let value = |c: &Cell| match by_cost {
        true => c.cost_usd.unwrap_or(0.0),
        false => c.requests as f64,
    };
    let largest = cells().map(value).fold(0.0, f64::max);
    let name = zone
        .iana_name()
        .map_or_else(String::new, |n| format!(" ({n})"));
    let _ = writeln!(out, "\nactivity by weekday and hour, local time{name}");
    let header: String = (0..24).map(|h| format!(" {h:02}")).collect();
    let _ = writeln!(out, "   {header}{:>10}{:>14}", "requests", "cost");
    for (day, row) in WEEKDAYS.iter().zip(&grid) {
        let marks: String = row
            .iter()
            .map(|c| format!("  {}", mark(c, value(c), largest)))
            .collect();
        let mut total = Cell::default();
        for cell in row {
            total.add(cell.requests, cell.cost_usd);
        }
        let cost = money(total.cost_usd);
        let _ = writeln!(out, "{day}{marks}{:>10}{cost:>14}", total.requests);
    }
    let measure = if by_cost { "cost" } else { "requests" };
    let scale = String::from_utf8_lossy(SCALE);
    let _ = writeln!(
        out,
        "intensity: {measure} of one cell, scale \"{scale}\" (blank: no activity, @: the largest)"
    );
    busiest(out, &grid);
}

/// The cells with the most requests, then the highest cost.
fn busiest(out: &mut String, grid: &Grid) {
    let mut cells: Vec<(&str, usize, &Cell)> = WEEKDAYS
        .iter()
        .zip(grid)
        .flat_map(|(day, row)| row.iter().enumerate().map(|(h, c)| (*day, h, c)))
        .filter(|(.., c)| c.requests > 0)
        .collect();
    // The sort is stable: on a tie, the earlier hour of the week is first.
    cells.sort_by(|(.., a), (.., b)| {
        let cost = |c: &Cell| c.cost_usd.unwrap_or(0.0);
        b.requests
            .cmp(&a.requests)
            .then(cost(b).total_cmp(&cost(a)))
    });
    let _ = writeln!(out, "busiest hours:");
    let _ = writeln!(
        out,
        "{:<10}{:<6}{:>10}{:>14}",
        "weekday", "hour", "requests", "cost"
    );
    for (day, hour, cell) in cells.into_iter().take(BUSIEST) {
        let clock = format!("{hour:02}:00");
        let cost = money(cell.cost_usd);
        let _ = writeln!(out, "{day:<10}{clock:<6}{:>10}{cost:>14}", cell.requests);
    }
}
