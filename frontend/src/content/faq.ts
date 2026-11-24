export interface FaqItem {
  question: string;
  answer: string;
}

// Concise answers drafted for the community FAQ and reviewed by the owner.
export const faqItems: FaqItem[] = [
  {
    question: 'What is FCAJ Da Nang?',
    answer:
      'The Da Nang chapter of AWS First Cloud AI Journey (FCAJ), a community for students and engineers who want to learn AWS, cloud and AI by building together',
  },
  {
    question: 'Who can join? Do I need cloud experience?',
    answer: 'Anyone curious about cloud and AI can join. No experience is needed; sessions range from beginner to advanced',
  },
  {
    question: 'Is it free?',
    answer: 'Yes. Community meetings are free to attend. Any exception is stated clearly on the event page',
  },
  {
    question: 'When and where do you meet?',
    answer:
      'We meet every Saturday. The time, venue or online link for each meeting is on its event page, and online links are shared with confirmed attendees',
  },
  {
    question: 'How do I register?',
    answer:
      'Create an account, verify your email, open an event and select Register. Every application is reviewed by an organizer. You will receive an email when a decision is made',
  },
  {
    question: 'What if applications exceed the target capacity?',
    answer:
      'You can still apply. The capacity is an advisory target, and organizers review every application manually',
  },
  {
    question: 'How do I check in?',
    answer: 'Open My events on your phone, select your event and show the QR code at the entrance',
  },
  {
    question: 'Can I cancel my registration?',
    answer:
      'You can withdraw a pending application or cancel a confirmed registration from My events while the event rules allow it',
  },
  {
    question: 'How do I become a speaker?',
    answer:
      'Open a meeting that is accepting talks and select Submit a talk. Organizers review every proposal and reply by email. First-time speakers are welcome',
  },
  {
    question: 'Will slides be shared after the meeting?',
    answer: 'When the speaker agrees, slides are shared on the event page after the session',
  },
  {
    question: 'How do I contact the organizers?',
    answer: 'Message us in the FCAJ Da Nang Facebook group',
  },
];
