//! The example to-dos a first run can start with: something for every list
//! and every layout. Their ids are the same on every device, so two that
//! each made them have one set once synced.

use std::collections::BTreeMap;

use crate::dates::add_days;
use crate::model::*;

pub struct Sample {
    pub state: State,
    /// By to-do.
    pub notes: Vec<(String, String)>,
}

const DAY: f64 = 86_400_000.0;
const WORK: &str = "seed-area-1";
const PERSONAL: &str = "seed-area-2";

struct Build<'a> {
    today: &'a str,
    now: f64,
    counts: BTreeMap<&'static str, usize>,
    sample: Sample,
}

/// A to-do being described: `task("Call").today().tag("Errand")`.
#[derive(Default)]
struct New {
    task: Task,
    note: Option<&'static str>,
}

fn task(title: impl Into<String>) -> New {
    New { task: Task { title: title.into(), ..Task::default() }, note: None }
}

impl New {
    fn when(mut self, when: impl Into<String>) -> Self {
        self.task.when = Some(when.into());
        self
    }
    fn due(mut self, day: impl Into<String>) -> Self {
        self.task.deadline = Some(day.into());
        self
    }
    fn at(mut self, start: u32, minutes: u32) -> Self {
        (self.task.start_minutes, self.task.duration_minutes) = (Some(start), Some(minutes));
        self
    }
    fn priority(mut self, priority: Priority) -> Self {
        self.task.priority = Some(priority);
        self
    }
    fn tag(mut self, tag: &str) -> Self {
        if !self.task.tags.iter().any(|t| t == tag) {
            self.task.tags.push(tag.into());
        }
        self
    }
    fn part_of(mut self, parent: &str) -> Self {
        self.task.parent_id = Some(parent.into());
        self
    }
    fn area(mut self, area: &str) -> Self {
        self.task.area_id = Some(area.into());
        self
    }
    fn done(mut self, at: f64) -> Self {
        (self.task.status, self.task.completed_at) = (Status::Completed, Some(at));
        self
    }
    fn note(mut self, note: &'static str) -> Self {
        self.note = Some(note);
        self
    }
}

impl Build<'_> {
    fn id(&mut self, kind: &'static str) -> String {
        let count = self.counts.entry(kind).or_default();
        *count += 1;
        format!("seed-{kind}-{count}")
    }

    fn day(&self, n: i64) -> String {
        add_days(self.today, n)
    }

    fn ago(&self, days: i64) -> f64 {
        self.now - days as f64 * DAY
    }

    fn project(&mut self, name: &str, emoji: &str, notes: &str, area: &str, color: &str, deadline: Option<i64>) -> String {
        let project = Project {
            id: self.id("proj"),
            name: name.into(),
            emoji: emoji.into(),
            notes: notes.into(),
            area_id: Some(area.into()),
            color: color.into(),
            deadline: deadline.map(|n| self.day(n)),
            created_at: self.now,
            ..Project::default()
        };
        let id = project.id.clone();
        self.sample.state.projects.push(project);
        id
    }

    fn sections<const N: usize>(&mut self, project: &str, titles: [&str; N]) -> [String; N] {
        let mut order = -1.0;
        titles.map(|title| {
            order += 1.0;
            let heading = Heading { id: self.id("head"), project_id: Some(project.into()), title: title.into(), order: Some(order), ..Heading::default() };
            let id = heading.id.clone();
            self.sample.state.headings.push(heading);
            id
        })
    }

    fn add(&mut self, new: New) -> String {
        let id = self.id("task");
        let order = self.sample.state.tasks.len() as f64;
        self.sample.state.tasks.push(Task { id: id.clone(), created_at: self.now, order: Some(order), ..new.task });
        if let Some(note) = new.note {
            self.sample.notes.push((id.clone(), note.into()));
        }
        id
    }

    /// In a project, and in its area as the older apps file it.
    fn file(&mut self, project: &str, section: Option<&String>, mut new: New) -> String {
        new.task.area_id = self.sample.state.projects.iter().find(|p| p.id == project).and_then(|p| p.area_id.clone());
        new.task.project_id = Some(project.into());
        new.task.heading_id = section.cloned();
        self.add(new)
    }

    fn checks(&mut self, mut new: New, items: &[(&str, bool)]) -> New {
        new.task.checklist = items.iter().map(|(title, done)| Check { id: self.id("chk"), title: (*title).into(), done: *done }).collect();
        new
    }
}

pub fn build(today: &str, now: f64) -> Sample {
    let mut b = Build { today, now, counts: BTreeMap::new(), sample: Sample { state: State::default(), notes: Vec::new() } };
    for (name, color) in [("Work", "#2b6fff"), ("Personal", "#1f9d55")] {
        let area = Area { id: b.id("area"), name: name.into(), color: color.into(), ..Area::default() };
        b.sample.state.areas.push(area);
    }
    launch(&mut b);
    trip(&mut b);
    loose(&mut b);
    conference(&mut b);
    redesign(&mut b);
    generated(&mut b);
    stress(&mut b);
    b.sample.state.tags = [
        "Design", "Frontend", "Backend", "DevOps", "QA", "Content", "Social", "Ops", "Finance", "Research", "Travel", "Errand", "Home", "Important", "Main Hall", "Room A", "Room B", "Room C", "Lounge",
    ]
    .map(Into::into)
    .into();
    b.sample
}

fn launch(b: &mut Build) {
    use Priority::*;
    let today = b.day(0);
    let p = b.project("Launch Website", "🚀", "Ship the new marketing site before the conference.", WORK, "#2b6fff", Some(12));
    let [design, dev, qa, marketing] = b.sections(&p, ["Design", "Development", "QA", "Marketing"]);

    let mockups = b.file(&p, Some(&design), task("Design mockups").priority(High).tag("Design").when(&today).due(b.day(3)).at(540, 60).note("Figma file in the shared drive."));
    b.file(&p, None, task("Wireframes").part_of(&mockups).done(b.ago(2)));
    let detailed = b.file(&p, None, task("Hi-fi mockups").part_of(&mockups));
    b.file(&p, None, task("Export assets @2x").part_of(&detailed));
    b.file(&p, Some(&design), task("Pick hero illustration").tag("Design").when(&today));

    let landing = b.file(&p, Some(&dev), task("Build the landing page").priority(High).tag("Frontend").when(&today).due(b.day(4)).at(840, 90));
    b.file(&p, None, task("Header component").part_of(&landing).done(b.ago(1)));
    b.file(&p, None, task("Hero section").part_of(&landing));
    b.file(&p, None, task("Footer").part_of(&landing).done(b.ago(1)));
    b.file(&p, Some(&dev), task("Set up CI pipeline").tag("DevOps").when(b.day(2)).due(b.day(5)));
    b.file(&p, Some(&dev), task("API integration").priority(Medium).tag("Backend").when(b.day(6)).due(b.day(9)));

    b.file(&p, Some(&qa), task("Write test plan").priority(Low).tag("QA").when(b.day(7)));
    b.file(&p, Some(&qa), task("Cross-browser testing").tag("QA").when(b.day(10)).due(b.day(12)));
    b.file(&p, Some(&qa), task("Fix reported bugs").done(b.ago(3)));

    let copy = task("Draft homepage copy").tag("Content").when(&today).at(660, 45);
    let copy = b.checks(copy, &[("Headline", false), ("Feature bullets", true), ("CTA", false)]);
    b.file(&p, Some(&marketing), copy);
    b.file(&p, Some(&marketing), task("Email newsletter").priority(Medium).tag("Content").due(b.day(8)));
    b.file(&p, Some(&marketing), task("Schedule launch tweets").tag("Social").when(b.day(14)));
    b.file(&p, Some(&marketing), task("Draft press release").tag("Content").done(b.ago(4)));
}

fn trip(b: &mut Build) {
    use Priority::*;
    let p = b.project("Weekend Trip", "🏔️", "Long weekend in the mountains.", PERSONAL, "#1f9d55", Some(6));
    let [planning, packing] = b.sections(&p, ["Planning", "Packing"]);
    b.file(&p, Some(&planning), task("Book hotel").tag("Travel").when(b.day(1)).due(b.day(3)));
    b.file(&p, Some(&planning), task("Rent a car").priority(Medium).tag("Travel").when(b.day(2)));
    let itinerary = b.file(&p, Some(&planning), task("Plan itinerary").when(b.day(4)));
    b.file(&p, None, task("Day 1 · hiking trail").part_of(&itinerary));
    b.file(&p, None, task("Day 2 · city tour").part_of(&itinerary));
    let list = b.checks(task("Make a packing list"), &[("Passport", false), ("Charger", true), ("Sunscreen", false), ("Hiking boots", false)]);
    b.file(&p, Some(&packing), list);
    b.file(&p, Some(&packing), task("Buy travel insurance").priority(Low).due(b.day(4)));
}

fn loose(b: &mut Build) {
    use Priority::*;
    let today = b.day(0);
    b.add(task("Welcome to Tally 👋").when(&today).note("Click a to-do to open it. Projects have layouts: List, Board, Calendar and Gantt."));
    let groceries = b.checks(task("Buy groceries").area(PERSONAL).when(&today).tag("Errand"), &[("Milk", false), ("Eggs", true), ("Coffee", false)]);
    b.add(groceries);
    let mut dentist = task("Call the dentist").area(PERSONAL).when(&today).due(&today).priority(High).tag("Errand");
    dentist.task.location = "Downtown Clinic".into();
    b.add(dentist);
    b.add(task("Renew passport").area(PERSONAL).when(b.day(9)).due(b.day(20)).tag("Important"));
    b.add(task("Reply to investor email").area(WORK).when(when::EVENING).priority(Medium));
    b.add(task("Evening run").area(PERSONAL).when(when::EVENING).tag("Home"));
    b.add(task("Read \"Shape Up\"").area(WORK).when(when::SOMEDAY));
    b.add(task("Learn to make fresh pasta").area(PERSONAL).when(when::SOMEDAY));
    b.add(task("Clear inbox of old notes"));
    b.add(task("Idea: automate the weekly report"));
    b.add(task("Set up new laptop").area(WORK).done(b.ago(1)));
    b.add(task("Submit expense report").area(WORK).done(b.ago(2)));
    let mut cancelled = task("Cancel unused subscription").area(PERSONAL).done(b.ago(5));
    cancelled.task.status = Status::Canceled;
    b.add(cancelled);
}

/// One busy day of parallel tracks, for the day planner.
fn conference(b: &mut Build) {
    let p = b.project("DevConf 2026", "🎤", "One-day developer conference — multiple rooms, parallel tracks.", WORK, "#e84393", Some(0));
    let sections = b.sections(&p, ["Keynotes & Main Stage", "Frontend Track", "Backend Track", "Workshops", "Community"]);
    let today = b.day(0);
    const SESSIONS: &[(usize, &str, u32, u32, &str)] = &[
        (0, "Registration & Coffee", 510, 30, "Main Hall"),
        (0, "Opening Keynote", 540, 60, "Main Hall"),
        (0, "Lunch & Networking", 750, 60, "Main Hall"),
        (0, "Closing Keynote", 1020, 45, "Main Hall"),
        (0, "Happy Hour", 1065, 60, "Rooftop"),
        (1, "React Server Components", 615, 45, "Room A"),
        (2, "Scaling Postgres to 1M writes", 615, 45, "Room B"),
        (3, "Design Systems Workshop", 615, 90, "Room C"),
        (1, "CSS Container Queries", 675, 45, "Room A"),
        (2, "Event-driven Microservices", 675, 45, "Room B"),
        (4, "Open Source Panel", 675, 45, "Lounge"),
        (3, "Testing Workshop", 720, 60, "Room C"),
        (1, "Signals & Fine-grained Reactivity", 825, 45, "Room A"),
        (2, "Rust for Services", 825, 45, "Room B"),
        (4, "Diversity in Tech", 825, 45, "Lounge"),
        (3, "Kubernetes Hands-on", 840, 90, "Room C"),
        (1, "Accessibility Patterns", 900, 45, "Room A"),
        (2, "Observability 101", 900, 45, "Room B"),
        (4, "Lightning Talks", 900, 60, "Lounge"),
        (1, "Edge Rendering", 960, 45, "Room A"),
        (2, "Zero-downtime Migrations", 960, 45, "Room B"),
        (3, "AI Pair Programming", 960, 60, "Room C"),
    ];
    for (section, title, start, minutes, room) in SESSIONS {
        b.file(&p, Some(&sections[*section]), task(*title).when(&today).at(*start, *minutes).tag(room));
    }
}

/// A plan over three months, for the Gantt chart.
fn redesign(b: &mut Build) {
    let p = b.project("Website Redesign", "🎨", "Full redesign & rebuild — a phased plan across the quarter.", WORK, "#6c5ce7", Some(86));
    let sections = b.sections(&p, ["Discovery", "Design", "Development", "Content", "QA & Testing", "Launch"]);
    const H: Option<Priority> = Some(Priority::High);
    const M: Option<Priority> = Some(Priority::Medium);
    // Section, title, first and last day from today, days since done.
    type Bar = (usize, &'static str, i64, i64, Option<Priority>, &'static str, Option<i64>);
    const BARS: &[Bar] = &[
        (0, "Stakeholder interviews", -12, -5, None, "Research", Some(6)),
        (0, "User research & surveys", -8, 2, None, "Research", Some(1)),
        (0, "Competitive analysis", -3, 6, M, "Research", None),
        (0, "Requirements & scope doc", 4, 12, H, "Content", None),
        (1, "Information architecture", 8, 16, None, "Design", None),
        (1, "Wireframes", 13, 25, H, "Design", None),
        (1, "Visual design system", 22, 40, None, "Design", None),
        (1, "High-fidelity mockups", 32, 46, M, "Design", None),
        (1, "Design review & sign-off", 44, 48, None, "Design", None),
        (2, "Frontend scaffolding", 25, 33, None, "Frontend", None),
        (2, "Component library", 32, 52, H, "Frontend", None),
        (2, "Page templates", 46, 63, None, "Frontend", None),
        (2, "CMS integration", 54, 69, M, "Backend", None),
        (2, "Search & API integration", 60, 73, None, "Backend", None),
        (3, "Copywriting", 35, 55, None, "Content", None),
        (3, "Photography & assets", 44, 56, None, "Content", None),
        (3, "Content migration", 60, 70, M, "Content", None),
        (4, "Cross-browser QA", 66, 76, None, "QA", None),
        (4, "Accessibility audit", 68, 77, H, "QA", None),
        (4, "Performance tuning", 72, 80, None, "QA", None),
        (4, "Bug bash & fixes", 76, 84, H, "QA", None),
        (5, "Staging deploy", 81, 83, None, "Ops", None),
        (5, "Final review", 83, 85, H, "Ops", None),
        (5, "Go live", 86, 86, H, "Ops", None),
        (5, "Post-launch monitoring", 87, 93, None, "Ops", None),
    ];
    for (section, title, first, last, priority, tag, done) in BARS {
        let mut new = task(*title).when(b.day(*first)).due(b.day(*last)).tag(tag);
        new.task.priority = *priority;
        if let Some(days) = done {
            new = new.done(b.ago(*days));
        }
        b.file(&p, Some(&sections[*section]), new);
    }
}

const TAGS: [&str; 10] = ["Design", "Frontend", "Backend", "QA", "Content", "Social", "Ops", "Finance", "Important", "Errand"];

/// Five projects of volume, spread over four months by arithmetic alone.
fn generated(b: &mut Build) {
    const VERBS: [&str; 24] = [
        "Draft", "Review", "Finalize", "Ship", "Test", "Plan", "Schedule", "Update", "Research", "Design", "Build", "Fix", "Coordinate", "Order", "Confirm", "Prepare", "Write", "Approve", "Send", "Book", "Audit", "Refine", "Estimate", "Migrate",
    ];
    const NOUNS: [&str; 24] = [
        "the spec", "the mockups", "vendor quotes", "the deck", "the API", "user flows", "the budget", "the timeline", "the invite list", "the layout", "the copy", "the tests", "the report", "the assets", "the contract", "the schedule", "the demo", "feedback", "the checklist", "the rollout", "the roadmap", "the metrics", "the backlog", "the release notes",
    ];
    const PROJECTS: [(&str, &str, &[&str]); 5] = [
        ("Mobile App v2", "#9b59b6", &["Discovery", "Design", "iOS", "Android", "Backend", "QA", "Release"]),
        ("Marketing Q3", "#e8554e", &["Strategy", "Content", "Social", "Email", "Paid Ads", "Analytics"]),
        ("Office Move", "#f5a623", &["Planning", "Vendors", "Packing", "IT Setup", "Furniture"]),
        ("Annual Conference", "#16a4a4", &["Venue", "Speakers", "Sponsors", "Logistics", "Marketing", "Catering", "Run of Show"]),
        ("Home Renovation", "#5b6b7b", &["Budget", "Kitchen", "Bathroom", "Painting", "Landscaping"]),
    ];
    let mut g = 0usize;
    for (pi, (name, color, titles)) in PROJECTS.into_iter().enumerate() {
        let p = b.project(name, "", "", if pi % 2 == 0 { WORK } else { PERSONAL }, color, Some(20 + pi as i64 * 15));
        for (si, title) in titles.iter().enumerate() {
            let [section] = b.sections(&p, [title]);
            b.sample.state.headings.last_mut().expect("just added").order = Some(si as f64);
            for _ in 0..7 + (g + si) % 6 {
                g += 1;
                let mut new = task(format!("{} {}", VERBS[g % 24], NOUNS[g * 7 % 24]));
                if g % 10 < 7 {
                    let day = b.day((g * 13 % 110) as i64 - 25);
                    if g % 5 < 2 {
                        new = new.due(add_days(&day, 3 + (g % 8) as i64));
                    }
                    new = new.when(day);
                } else if g % 10 == 7 {
                    new = new.when(when::SOMEDAY);
                }
                if g.is_multiple_of(3) {
                    new = new.priority(Priority::High);
                }
                if g.is_multiple_of(2) {
                    new = new.tag(TAGS[g % 10]);
                }
                if g.is_multiple_of(4) {
                    new = new.tag(TAGS[g * 3 % 10]);
                }
                let done = g.is_multiple_of(9);
                if done {
                    new = new.done(b.ago((g % 20) as i64));
                }
                let id = b.file(&p, Some(&section), new);
                if g.is_multiple_of(11) && !done {
                    b.file(&p, None, task("Sub-task A").part_of(&id));
                    let second = task("Sub-task B").part_of(&id);
                    b.file(&p, None, if g.is_multiple_of(22) { second.done(b.ago(1)) } else { second });
                }
            }
        }
    }
}

/// Two thousand to-dos in one project, to see that long lists stay quick.
fn stress(b: &mut Build) {
    let p = b.project("Stress Test · 2k", "🧪", "2000 tasks to stress-test rendering across all views.", WORK, "#636e72", None);
    for si in 0..20usize {
        let [section] = b.sections(&p, [format!("Batch {}", si + 1).as_str()]);
        b.sample.state.headings.last_mut().expect("just added").order = Some(si as f64);
        for n in si * 100..(si + 1) * 100 {
            let mut new = task(format!("Task #{}", n + 1));
            if n.is_multiple_of(7) {
                new = new.priority(Priority::ALL[n % 3]);
            }
            if n.is_multiple_of(3) {
                new = new.tag(TAGS[n % 10]);
            }
            if n.is_multiple_of(11) {
                new = new.done(b.ago((n % 30) as i64));
            }
            b.file(&p, Some(&section), new);
        }
    }
}
