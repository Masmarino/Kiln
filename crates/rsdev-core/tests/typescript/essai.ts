enum Etat {
  Ouvert = 'ouvert',
}

interface Chat {
  nom: string;
  etat: Etat;
}

class Refuge {
  constructor(private readonly chats: Chat[] = []) {}

  ajoute(nom: string): Chat {
    const chat: Chat = { nom, etat: Etat.Ouvert };
    this.chats.push(chat);
    return chat;
  }
}

const mina = new Refuge().ajoute('Mina');
console.log(mina.nom, mina.etat);
