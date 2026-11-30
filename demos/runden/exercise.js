const questions = [
  [
    "Runde 347 auf Hunderter.",
    "300",
    "347 liegt näher an 300 als an 400."
  ],
  [
    "Runde 684 auf Hunderter.",
    "700",
    "684 liegt näher an 700 als an 600."
  ],
  [
    "Runde beide Summanden auf Hunderter. Wie groß ist ungefähr 347 + 684?",
    "1000",
    "Der Überschlag lautet 300 + 700 = 1000."
  ]
];
let step = thia.load()?.step ?? 0;

function showQuestion() {
  const finished = step >= questions.length;
  thia.set("question", { text: finished ? "Du hast alle Aufgaben gelöst." : questions[step][0] });
  thia.set("exercise", { hidden: finished });
  thia.set("answer", { value: "", disabled: false });
  thia.set("feedback", { text: "" });
  thia.set("next", { hidden: true });
}

thia.on("exercise", "submit", async () => {
  const { value } = await thia.read("answer");
  const [, expected, explanation] = questions[step];
  if (value.trim() !== expected) {
    thia.set("feedback", { text: "Versuch es noch einmal." });
    return;
  }
  thia.set("feedback", { text: "Richtig! " + explanation });
  thia.set("answer", { disabled: true });
  thia.set("next", { hidden: false });
});

thia.on("next", "click", () => {
  step += 1;
  thia.save({ step });
  showQuestion();
});

showQuestion();
