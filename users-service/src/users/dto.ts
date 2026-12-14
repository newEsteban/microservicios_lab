import { IsEmail, IsNotEmpty, MaxLength } from 'class-validator';

export class CreateUserDto {
  @IsNotEmpty()
  @MaxLength(120)
  name: string;

  @IsEmail()
  email: string;
}

// Contrato del evento publicado por orders-service (Rust).
export interface OrderCreatedEvent {
  order_id: number;
  user_id: number;
  product_id: number;
  quantity: number;
  total_cents: number;
}
