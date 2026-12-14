import { Body, Controller, Get, Logger, Param, ParseIntPipe, Post } from '@nestjs/common';
import { EventPattern, Payload } from '@nestjs/microservices';
import { CreateUserDto, OrderCreatedEvent } from './dto';
import { UsersService } from './users.service';

@Controller()
export class UsersController {
  private readonly logger = new Logger(UsersController.name);

  constructor(private readonly users: UsersService) {}

  @Get('health')
  health() {
    return { status: 'ok', service: 'users-service' };
  }

  @Post('users')
  create(@Body() dto: CreateUserDto) {
    return this.users.create(dto);
  }

  @Get('users')
  findAll() {
    return this.users.findAll();
  }

  @Get('users/:id')
  findOne(@Param('id', ParseIntPipe) id: number) {
    return this.users.findOne(id);
  }

  // Consumidor de eventos: mismo evento que consume catalog-service (fan-out).
  @EventPattern('orders.created')
  async onOrderCreated(@Payload() evt: OrderCreatedEvent) {
    this.logger.log(`orders.created recibido: order=${evt.order_id} user=${evt.user_id}`);
    await this.users.incrementOrders(evt.user_id);
  }
}
