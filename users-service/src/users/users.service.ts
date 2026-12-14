import { ConflictException, Injectable, NotFoundException } from '@nestjs/common';
import { InjectRepository } from '@nestjs/typeorm';
import { QueryFailedError, Repository } from 'typeorm';
import { CreateUserDto } from './dto';
import { User } from './user.entity';

@Injectable()
export class UsersService {
  constructor(@InjectRepository(User) private readonly repo: Repository<User>) {}

  async create(dto: CreateUserDto): Promise<User> {
    try {
      return await this.repo.save(this.repo.create(dto));
    } catch (e) {
      // 23505 = unique_violation en Postgres
      if (e instanceof QueryFailedError && (e as any).driverError?.code === '23505') {
        throw new ConflictException('email already registered');
      }
      throw e;
    }
  }

  findAll(): Promise<User[]> {
    return this.repo.find({ order: { id: 'ASC' } });
  }

  async findOne(id: number): Promise<User> {
    const user = await this.repo.findOneBy({ id });
    if (!user) throw new NotFoundException('user not found');
    return user;
  }

  async incrementOrders(userId: number): Promise<void> {
    // Incremento atómico en SQL (sin read-modify-write) para tolerar concurrencia.
    await this.repo.increment({ id: userId }, 'ordersCount', 1);
  }
}
