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
const $ = id => document.getElementById(id);

function showQuestion() {
  const finished = step >= questions.length;
  $("question").textContent = finished ? "Du hast alle Aufgaben gelöst." : questions[step][0];
  $("exercise").hidden = finished;
  $("answer").value = "";
  $("answer").disabled = false;
  $("feedback").textContent = "";
  $("next").hidden = true;
}

$("exercise").addEventListener("submit", () => {
  const [, expected, explanation] = questions[step];
  if ($("answer").value.trim() !== expected) {
    $("feedback").textContent = "Versuch es noch einmal.";
    return;
  }
  $("feedback").textContent = "Richtig! " + explanation;
  $("answer").disabled = true;
  $("next").hidden = false;
});

$("next").addEventListener("click", () => {
  step += 1;
  thia.save({ step });
  showQuestion();
});

showQuestion();
